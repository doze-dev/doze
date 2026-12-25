#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;
use std::path::Path;

/// A temporary directory of its own, removed when dropped.
pub(crate) struct Dir(pub PathBuf);

impl Dir {
    pub(crate) fn new(name: &str) -> Dir {
        // Counted, not told apart by the time: two tests can start within one tick of the clock.
        static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("dzc-set-{name}-{}-{n}", std::process::id()));
        // What a killed run with this process id left.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A whole set in `dir`: an engine of `version` from `commit`, its files' contents `fill`.
pub(crate) fn make_set(dir: &Path, version: &str, commit: &str, dirty: bool, fill: &str) -> Set {
    make_set_with(DAEMON, dir, version, commit, dirty, fill)
}

/// The same, its daemon under the name `daemon`.
pub(crate) fn make_set_with(
    daemon: &str,
    dir: &Path,
    version: &str,
    commit: &str,
    dirty: bool,
    fill: &str,
) -> Set {
    std::fs::create_dir_all(dir).unwrap();
    let mut files = String::new();
    for (i, name) in [daemon, "doze-vmm", "Image", "initramfs.cpio"]
        .iter()
        .enumerate()
    {
        let bytes = format!("{name} {fill}");
        std::fs::write(dir.join(name), &bytes).unwrap();
        let sha = hex::encode(Sha256::digest(bytes.as_bytes()));
        let comma = if i == 0 { "" } else { "," };
        files.push_str(&format!(
            "{comma}\"{name}\": {{\"bytes\": {}, \"sha256\": \"{sha}\"}}",
            bytes.len()
        ));
    }
    let manifest = format!(
        "{{\"format\": 1, \"engine\": \"{version}\", \"commit\": \"{commit}\", \"dirty\": {dirty}, \
         \"guest_proto\": 1, \"files\": {{{files}}}}}"
    );
    std::fs::write(dir.join(MANIFEST), manifest).unwrap();
    Set::read(dir).unwrap()
}

#[test]
fn versions_are_in_semvers_order() {
    let order = [
        "0.9.9",
        "1.0.0-alpha",
        "1.0.0-alpha.1",
        "1.0.0-beta",
        "1.0.0-beta.2",
        "1.0.0-beta.11",
        "1.0.0",
        "1.0.1",
        "1.2.0",
        "10.0.0",
    ];
    for pair in order.windows(2) {
        assert_eq!(compare(pair[0], pair[1]), Some(Ordering::Less), "{pair:?}");
        assert_eq!(
            compare(pair[1], pair[0]),
            Some(Ordering::Greater),
            "{pair:?}"
        );
    }
    assert_eq!(compare("1.0.0+build", "1.0.0"), Some(Ordering::Equal));
    for bad in ["1.0", "1.0.0.0", "v1.0.0", "", "a.b.c"] {
        assert_eq!(compare(bad, "1.0.0"), None, "{bad}");
    }
}

/// The adoption table: every pairing of this front door's set with the one in use.
#[test]
fn the_newer_set_provides_the_engine_and_nothing_goes_backwards() {
    let d = Dir::new("adopt");
    let set = |n: &str, v: &str, c: &str, dirty: bool| make_set(&d.0.join(n), v, c, dirty, n);
    let r3 = set("r3", "0.3.0", "aaaaaaaaaaaaaaaa", false);
    let r3b = set("r3b", "0.3.0", "bbbbbbbbbbbbbbbb", false);
    let r4 = set("r4", "0.4.0", "cccccccccccccccc", false);
    let dev3 = set("dev3", "0.3.0", "dddddddddddddddd", true);
    let dev3b = set("dev3b", "0.3.0", "eeeeeeeeeeeeeeee", true);
    let dev4 = set("dev4", "0.4.0", "ffffffffffffffff", true);
    let odd = set("odd", "next", "0000000000000000", false);
    let table: [(&Set, Option<&Set>, Adopt); 11] = [
        (&r3, None, Adopt::Fresh),
        (&dev3, None, Adopt::Fresh),
        (&r3, Some(&r3), Adopt::Already),
        (&r4, Some(&r3), Adopt::Newer),
        (&r3, Some(&r4), Adopt::Keep(Why::NewerThere)),
        (&r3b, Some(&r3), Adopt::Keep(Why::SameVersion)),
        (&dev4, Some(&r3), Adopt::Keep(Why::DirtyOverClean)),
        (&r3, Some(&dev3), Adopt::Keep(Why::SameVersion)),
        (&r4, Some(&dev3), Adopt::Newer),
        (&dev3b, Some(&dev3), Adopt::Newer),
        (&odd, Some(&r3), Adopt::Keep(Why::Unknown)),
    ];
    for (own, in_use, want) in table {
        assert_eq!(
            adopt(own, in_use),
            want,
            "{} over {:?}",
            own.name(),
            in_use.map(Set::name)
        );
    }
    assert_eq!(r3.name(), "0.3.0-aaaaaaaaaaaa");
    assert_eq!(dev3.name(), "0.3.0-dddddddddddd-dirty");
}

#[test]
fn a_copy_is_checked_whole_and_made_once() {
    let d = Dir::new("copy");
    let set = make_set(&d.0.join("set"), "0.3.0", "abcdef0123456789", false, "x");
    let engines = d.0.join("engine");
    let copy_dir = copy(&set, &engines).unwrap();
    assert_eq!(copy_dir, engines.join("0.3.0-abcdef012345"));
    assert_eq!(Set::read(&copy_dir).unwrap().raw, set.raw);
    assert_eq!(
        std::fs::read_to_string(copy_dir.join("Image")).unwrap(),
        "Image x"
    );
    // Made once: a second copy is the first, untouched.
    let marker = copy_dir.join("kept");
    std::fs::write(&marker, "").unwrap();
    assert_eq!(copy(&set, &engines).unwrap(), copy_dir);
    assert!(marker.exists());

    // A program from before the daemon's new name asks this copy for the old one, and finds the same daemon.
    let before = copy_dir.join(DAEMON_BEFORE);
    assert_eq!(std::fs::read_link(&before).unwrap(), Path::new(DAEMON));
    assert!(before.is_file());
    // A set of the old name is copied as it is.
    let old = d.0.join("old");
    let old = make_set_with(
        DAEMON_BEFORE,
        &old,
        "0.1.10",
        "aaaaaaaaaaaaaaaa",
        false,
        "z",
    );
    let old = copy(&old, &engines).unwrap();
    assert!(
        old.join(DAEMON_BEFORE)
            .symlink_metadata()
            .unwrap()
            .is_file()
    );
    assert!(!old.join(DAEMON).exists());

    // A file changed after the set was built: refused, and nothing half made is left.
    let other = make_set(&d.0.join("bad"), "0.4.0", "1234567890abcdef", false, "y");
    std::fs::write(other.dir.join("doze-vmm"), "tampered").unwrap();
    let refused = copy(&other, &engines).unwrap_err();
    assert!(refused.contains("changed after it was built"), "{refused}");
    assert!(!engines.join("0.4.0-1234567890ab").exists());
    assert!(!engines.join(".0.4.0-1234567890ab.partial").exists());
}

#[test]
fn a_manifest_may_not_name_a_file_outside_its_set() {
    let d = Dir::new("names");
    for bad in ["../evil", "a/b", "..", "manifest.json", ""] {
        let m = format!(
            "{{\"engine\": \"0.1.0\", \"commit\": \"c\", \"files\": {{\"{bad}\": {{\"bytes\": 1, \"sha256\": \"x\"}}}}}}"
        );
        std::fs::write(d.0.join(MANIFEST), m).unwrap();
        let refused = Set::read(&d.0).unwrap_err();
        assert!(refused.contains("not a file name"), "{bad}: {refused}");
    }
}

#[test]
fn pruning_keeps_the_copy_in_use_and_the_one_before() {
    let d = Dir::new("prune");
    for name in ["0.1.0-a", "0.2.0-b", "0.3.0-c", ".0.4.0-d.partial"] {
        std::fs::create_dir_all(d.0.join(name)).unwrap();
    }
    std::fs::write(d.0.join("state.json"), "{}").unwrap();
    let gone = prune(&d.0, &["0.3.0-c", "0.2.0-b"]);
    assert_eq!(gone, [d.0.join(".0.4.0-d.partial"), d.0.join("0.1.0-a")]);
    assert!(d.0.join("0.2.0-b").is_dir() && d.0.join("0.3.0-c").is_dir());
    assert!(d.0.join("state.json").is_file());
}

#[test]
fn the_state_remembers_one_step_back_and_each_front_door() {
    let d = Dir::new("state");
    let mut s = State::read(&d.0);
    assert_eq!(s, State::default());
    s.switched("0.3.0-a");
    s.door("dzc", Path::new("/opt/homebrew/libexec/doze-containers"));
    s.pending = Some("0.4.0-b".to_owned());
    s.switched("0.4.0-b");
    s.switched("0.4.0-b");
    s.door(
        "doze",
        Path::new("/Applications/Doze.app/Contents/Resources/containers"),
    );
    s.door("dzc", Path::new("/usr/local/libexec/doze-containers"));
    s.write(&d.0).unwrap();
    let back = State::read(&d.0);
    assert_eq!(back.in_use.as_deref(), Some("0.4.0-b"));
    assert_eq!(back.previous.as_deref(), Some("0.3.0-a"));
    assert_eq!(back.pending, None);
    let doors: Vec<&str> = back.doors.iter().map(|d| d.program.as_str()).collect();
    assert_eq!(doors, ["doze", "dzc"]);
    assert_eq!(
        back.doors[1].set,
        Path::new("/usr/local/libexec/doze-containers")
    );
}

/// The JSON's `decided` is read by scripts: its words are pinned here, apart from the types' names.
#[test]
fn the_decision_has_its_own_words_in_the_json() {
    let said: Vec<&str> = [
        Adopt::Fresh,
        Adopt::Newer,
        Adopt::Already,
        Adopt::Keep(Why::NewerThere),
        Adopt::Keep(Why::SameVersion),
        Adopt::Keep(Why::DirtyOverClean),
        Adopt::Keep(Why::Unknown),
    ]
    .into_iter()
    .map(Adopt::word)
    .collect();
    assert_eq!(
        said,
        [
            "Fresh",
            "Newer",
            "Already",
            "Keep(NewerThere)",
            "Keep(SameVersion)",
            "Keep(DirtyOverClean)",
            "Keep(Unknown)"
        ]
    );
}
