#![allow(clippy::unwrap_used)]

use super::*;

fn write(dir: &Path, rel: &str, body: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

fn pats(p: &[&str]) -> Vec<String> {
    p.iter().map(|s| (*s).to_string()).collect()
}

/// Go's `TestMatch`, and `path.Match`'s classes and escapes as Go answers them (asked of Go's `inputs.Match`).
#[test]
fn match_is_gos() {
    let cases = [
        ("migrations/*.sql", "migrations/001.sql", true),
        ("migrations/*.sql", "migrations/sub/001.sql", false),
        ("migrations/*.sql", "other/001.sql", false),
        ("**/*.go", "main.go", true),
        ("**/*.go", "cmd/api/main.go", true),
        ("**/*.go", "cmd/api/main.js", false),
        ("cmd/**", "cmd/api/main.go", true),
        ("cmd/**", "cmd", true),
        ("cmd/**/main.go", "cmd/main.go", true),
        ("cmd/**/main.go", "cmd/a/b/main.go", true),
        ("go.mod", "go.mod", true),
        ("go.mod", "sub/go.mod", false),
        ("file?.txt", "file1.txt", true),
        ("file?.txt", "file10.txt", false),
        ("[a-c]x", "bx", true),
        ("[^a-c]x", "bx", false),
        ("[]a]", "a", false),
        ("a\\*", "a*", true),
        ("[a-]", "a", false),
        ("[\\]]", "]", true),
        ("*[", "x[", false),
        ("é?", "éè", true),
    ];
    for (p, n, want) in cases {
        assert_eq!(matches(p, n), want, "{p} {n}");
    }
}

/// Go's `TestHashChangesOnlyWithAnInput`, and the hash Go computes for the same files (so a task Go recorded as done
/// is not run again after the switch).
#[test]
fn the_hash_changes_only_with_an_input_and_is_gos() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path();
    write(dir, "migrations/001.sql", "create table a;");
    write(dir, "migrations/002.sql", "create table b;");
    write(dir, "README.md", "hello");
    let p = pats(&["migrations/*.sql"]);
    let (h0, n) = hash(dir, &p);
    assert_eq!(
        (h0.as_str(), n),
        (
            "1a7caaac7b714dab51c7d0df6dc5e86b0585b98768416257315e9cf338ea8bec",
            2
        )
    );
    write(dir, "README.md", "changed outside the inputs");
    assert_eq!(hash(dir, &p).0, h0);
    write(dir, "migrations/002.sql", "create table b2;");
    let (h1, _) = hash(dir, &p);
    assert_ne!(h1, h0);
    write(dir, "migrations/003.sql", "create table c;");
    let (h2, n) = hash(dir, &p);
    assert!(h2 != h1 && n == 3);
    std::fs::remove_file(dir.join("migrations/001.sql")).unwrap();
    let (h3, n) = hash(dir, &p);
    assert!(h3 != h2 && n == 2);
}

/// Go's `TestNothingMatchedIsAStableHash`: the empty sha256.
#[test]
fn nothing_matched_is_a_stable_hash() {
    let t = tempfile::tempdir().unwrap();
    let p = pats(&["nope/**/*.x"]);
    let (a, n) = hash(t.path(), &p);
    assert_eq!(
        (a.as_str(), n),
        (
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            0
        )
    );
}

/// Go's `TestHeavyFoldersAreSkippedUnlessNamed`; a pattern naming one file, and `./`.
#[test]
fn heavy_folders_are_skipped_unless_named() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path();
    write(dir, "src/a.js", "1");
    write(dir, "node_modules/pkg/index.js", "2");
    write(dir, ".git/x.js", "3");
    assert_eq!(files(dir, &pats(&["**/*.js"])), ["src/a.js"]);
    assert_eq!(
        files(dir, &pats(&["node_modules/**/*.js"])),
        ["node_modules/pkg/index.js"]
    );
    assert_eq!(files(dir, &pats(&["./src/a.js"])), ["src/a.js"]);
}

/// What a tool filled is no place for a save, by its name or by what it says of itself, unless the pattern names it; a
/// folder that only has the name of such a one is looked into, and a hash reads all of them as it always did.
#[test]
fn a_look_for_saves_leaves_out_what_tools_filled() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path();
    for f in [
        "src/a.js",
        "dist/b.js",
        "target/c.js",
        "vendor/target/d.js",
        "vendor/target/CACHEDIR.TAG",
        "env/lib/python3.13/site-packages/e.js",
        "api/pyvenv.cfg",
        "api/lib/python3.13/site-packages/g.js",
        "api/lib/h.js",
        "own/CACHEDIR.TAG",
        "own/i.js",
        "web/.next/f.js",
        "node_modules/g.js",
    ] {
        write(dir, f, "x");
    }
    let saves = |pat: &str| {
        let mut walk = Walk {
            saves: true,
            ..Walk::default()
        };
        walk.of(dir, pat);
        let names = walk.files.into_keys();
        names
            .map(|n| String::from_utf8(n).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        saves("**/*.js"),
        ["api/lib/h.js", "dist/b.js", "src/a.js", "target/c.js"]
    );
    assert_eq!(saves("vendor/target/*.js"), ["vendor/target/d.js"]);
    let inside = "env/lib/python3.13/site-packages/*.js";
    assert_eq!(saves(inside), ["env/lib/python3.13/site-packages/e.js"]);
    // What nobody would expect to be left alone is told.
    assert_eq!(left_alone(dir, "**/*.js"), [dir.join("own")]);
    assert!(left_alone(dir, "own/*.js").is_empty());
    assert!(left_alone(dir, "**/*.ts").is_empty());
    assert_eq!(saves("web/.next/*.js"), ["web/.next/f.js"]);
    assert_eq!(
        files(dir, &pats(&["**/*.js"])),
        [
            "api/lib/h.js",
            "api/lib/python3.13/site-packages/g.js",
            "dist/b.js",
            "env/lib/python3.13/site-packages/e.js",
            "own/i.js",
            "src/a.js",
            "target/c.js",
            "vendor/target/d.js",
            "web/.next/f.js"
        ]
    );
}

/// Many stars against a long name answer at once (a naive backtracker took 9.4 s at 50).
#[test]
fn many_stars_are_linear() {
    let t = std::time::Instant::now();
    let name = "a".repeat(200);
    assert!(!matches("*a*a*a*a*a*a*a*a*b", &name));
    assert!(matches("*a*a*a*a*a*a*a*a*", &name));
    assert!(
        t.elapsed() < std::time::Duration::from_millis(500),
        "{:?}",
        t.elapsed()
    );
}

/// On Unix a backslash escapes, as in Go (`filepath.ToSlash` changes nothing there).
#[test]
fn a_backslash_escapes_where_it_is_not_the_separator() {
    if std::path::MAIN_SEPARATOR == '\\' {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    write(t.path(), "a*", "x");
    write(t.path(), "ab", "y");
    assert_eq!(files(t.path(), &pats(&["a\\*"])), ["a*"]);
}

/// Go's `filepath.Join`: an absolute pattern is under the task's folder, so a file outside it is never an input.
#[test]
fn an_absolute_pattern_stays_under_the_folder() {
    let (t, outside) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    write(outside.path(), "x.sql", "outside");
    let p = vec![outside.path().join("x.sql").to_string_lossy().into_owned()];
    assert_eq!(hash(t.path(), &p).1, 0, "{:?}", files(t.path(), &p));
}

/// Go's `WalkDir` does not walk into a root that is a link to a folder: `migrations/*.sql` matches nothing, and
/// `migrations/**` matches the link alone, which hashes as nothing. Needs `ln`, skipped without it.
#[test]
fn a_linked_root_folder_is_not_walked_as_go() {
    let (t, real) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    write(real.path(), "1.sql", "one");
    let made = std::process::Command::new("ln")
        .arg("-s")
        .arg(real.path())
        .arg(t.path().join("migrations"))
        .status();
    // Git Bash on Windows "links" by copying the folder: that is no link.
    let linked = std::fs::symlink_metadata(t.path().join("migrations"))
        .is_ok_and(|m| m.file_type().is_symlink());
    if !made.is_ok_and(|s| s.success()) || !linked {
        return;
    }
    let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    assert_eq!(
        hash(t.path(), &pats(&["migrations/*.sql"])),
        (empty.into(), 0)
    );
    assert_eq!(files(t.path(), &pats(&["migrations/**"])), ["migrations"]);
    assert_eq!(hash(t.path(), &pats(&["migrations/**"])).0, empty);
}

/// Many `**` against a deep path is decided once per pair of segments: the fuzzer's timeout found the exponential
/// search (every split at every `**`).
#[test]
fn many_double_stars_against_a_deep_path_answer_at_once() {
    let pattern = vec!["**/a"; 40].join("/") + "/b";
    let name = vec!["a"; 60].join("/");
    let started = std::time::Instant::now();
    assert!(!matches(&pattern, &name));
    assert!(matches(&pattern, &(name.clone() + "/b")));
    assert!(
        started.elapsed() < std::time::Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
}

/// A FIFO among the inputs is matched but never read: a read would wait for a writer that may never come, and
/// with it the task's stop and the daemon's exit.
#[cfg(unix)]
#[test]
fn a_fifo_input_is_not_read() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path();
    write(dir, "a.sql", "create table a;");
    let made = std::process::Command::new("mkfifo")
        .arg(dir.join("b.sql"))
        .status();
    if !made.is_ok_and(|s| s.success()) {
        return;
    }
    let (h, n) = hash(dir, &pats(&["*.sql"]));
    assert_eq!(n, 2);
    assert_eq!(
        h,
        hash(dir, &pats(&["a.sql"])).0,
        "skipped, as an unreadable file is"
    );
}

/// An abandoned hash gives up before reading on: a large input is not read to its end for nobody.
#[test]
fn an_abandoned_hash_gives_up() {
    let t = tempfile::tempdir().unwrap();
    write(t.path(), "a.sql", "create table a;");
    let abandon = std::sync::atomic::AtomicBool::new(true);
    assert_eq!(hash_unless(t.path(), &pats(&["*.sql"]), &abandon), None);
}
