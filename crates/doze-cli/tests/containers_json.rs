//! The `doze/v2` contract of `doze containers -o json`, byte for byte: each case runs
//! against a scripted engine (tests/fixtures/engine/*.ndjson) and its stdout is `tests/json/<case>.json`, its stderr
//! (an error document) `tests/json/<case>.stderr.json`. Every document carries `schema` and `kind`; stdout is empty
//! on failure. `DOZE_BLESS=1` rewrites the files.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;

use doze_cli::Terminals;
use std::path::Path;

/// (case, engine script or none, the command after `doze`, the exit code)
const CASES: &[(&str, Option<&str>, &str, u8)] = &[
    ("container-list", Some("awake"), "containers -o json", 0),
    ("container-list-all", Some("awake"), "cs -a -o json", 0),
    (
        "container-address",
        Some("web"),
        "containers open site -o json",
        0,
    ),
    (
        "engine-status",
        Some("awake"),
        "containers status -o json",
        0,
    ),
    (
        "engine-stopped",
        Some("awake"),
        "containers engine stop --force -o json",
        0,
    ),
    (
        "error-containers-running",
        Some("awake"),
        "containers engine stop -o json",
        9,
    ),
    ("error-command-line", None, "containers ps --al -o json", 2),
    ("disk", Some("awake"), "containers disk -o json", 0),
    (
        "reclaim-dry-run",
        Some("awake"),
        "containers clean --dry-run -o json",
        0,
    ),
    ("reclaim", Some("awake"), "containers clean -y -o json", 0),
    (
        "reclaim-nothing",
        Some("asleep"),
        "containers clean -y -o json",
        0,
    ),
    (
        "error-volumes-need-typing",
        Some("volumes"),
        "containers clean --volumes -y -o json",
        9,
    ),
    ("engine-woke", Some("asleep"), "containers wake -o json", 0),
    (
        "engine-watch",
        Some("asleep"),
        "containers status -w -o json",
        0,
    ),
    (
        "checks-quick",
        Some("awake"),
        "containers doctor --quick -o json",
        0,
    ),
    ("docker-env", Some("asleep"), "containers env -o json", 0),
    // The script answers only the seconds it names, so this holds what is sent.
    (
        "engine-warm",
        Some("awake"),
        "containers engine warm 5m -o json",
        0,
    ),
    (
        "error-warm-time",
        None,
        "containers engine warm soon -o json",
        2,
    ),
    (
        "engine-settings",
        Some("awake"),
        "containers settings -o json",
        0,
    ),
    // The script answers only the ceiling it names, so this holds what is sent.
    (
        "engine-settings-memory",
        Some("awake"),
        "containers settings memory 8g -o json",
        0,
    ),
    (
        "error-settings-memory",
        None,
        "containers settings memory 8 -o json",
        2,
    ),
    ("names", Some("awake"), "containers names -o json", 0),
    ("error-no-engine", None, "containers -o json", 10),
    (
        "error-other-protocol",
        Some("other-proto"),
        "containers status -o json",
        10,
    ),
];

/// Cases whose words differ by system (no engine: the notes say what starts it on each): their documents are
/// `<case>.<os>.json` and `<case>.<os>.stderr.json`, `os` as `std::env::consts::OS` says it.
const PER_OS: &[&str] = &["error-no-engine", "error-other-protocol", "checks-quick"];

/// Where `case`'s document is written (`ext`: `json` for stdout, `stderr.json`).
fn doc_file(dir: &Path, case: &str, ext: &str) -> std::path::PathBuf {
    if PER_OS.contains(&case) {
        dir.join(format!("{case}.{}.{ext}", std::env::consts::OS))
    } else {
        dir.join(format!("{case}.{ext}"))
    }
}

/// The scripted engine `name` (tests/fixtures/engine), serving in `run`.
fn engine(run: &std::path::Path, name: &str) -> doze_containers_client::fake::FakeEngine {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/fixtures/engine/{name}.ndjson"));
    doze_containers_client::fake::FakeEngine::from_file(run, &file).unwrap()
}

#[test]
fn every_document_is_as_written() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/json");
    let bless = std::env::var_os("DOZE_BLESS").is_some();
    let mut failed = Vec::new();
    for (case, script, line, code) in CASES {
        let sb = fixture::Sandbox::new("json");
        let run = sb.root.join("run");
        let mut host = fixture::FakeHost {
            system: Some(sb.root.join("system")),
            now: Some(std::time::UNIX_EPOCH + std::time::Duration::from_millis(1_796_374_800_000)),
            ..fixture::FakeHost::default()
        };
        host.env
            .insert("DOZE_CONTAINERS_RUN".into(), run.display().to_string());
        host.env
            .insert("PATH".into(), sb.root.join("bin").display().to_string());
        let docker = sb.root.join("bin/docker");
        std::fs::create_dir_all(docker.parent().unwrap()).unwrap();
        std::fs::write(&docker, "").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).unwrap();
        let _engine = script.map(|s| engine(&run, s));
        let args: Vec<&str> = line.split(' ').collect();
        let ran = fixture::run(&sb, &host, Terminals::default(), false, &args);
        assert!(host.opened.borrow().is_empty(), "{case}: a page was opened");
        let root = sb.root.display().to_string();
        let norm = |s: &str| socket_length(&s.replace(&root, "{sandbox}"));
        let (out, err) = (norm(&ran.stdout), norm(&ran.stderr));
        assert_eq!(
            ran.code, *code,
            "{case}: doze {line}\nstdout: {out}\nstderr: {err}"
        );
        if *code != 0 && *case != "engine-watch" {
            assert!(out.is_empty(), "{case}: stdout on failure: {out}");
        }
        for text in [&out, &err] {
            for doc in documents(text) {
                assert_eq!(doc["schema"], "doze/v2", "{case}: {doc}");
                assert!(doc["kind"].is_string(), "{case}: no kind: {doc}");
            }
        }
        for (file, got) in [
            (doc_file(&dir, case, "json"), &out),
            (doc_file(&dir, case, "stderr.json"), &err),
        ] {
            let want = std::fs::read_to_string(&file).unwrap_or_default();
            if &want == got {
                continue;
            }
            if bless {
                if got.is_empty() {
                    let _ = std::fs::remove_file(&file);
                } else {
                    std::fs::create_dir_all(&dir).unwrap();
                    std::fs::write(&file, got).unwrap();
                }
            } else {
                failed.push(format!(
                    "--- {}\nwant:\n{want}\ngot:\n{got}",
                    file.display()
                ));
            }
        }
    }
    assert!(
        failed.is_empty(),
        "documents differ (DOZE_BLESS=1 rewrites them):\n{}",
        failed.join("\n")
    );
}

/// What differs by machine, said one way: the length of the socket's path (as long as the sandbox's) as {n}, and
/// the machine's own word.
fn socket_length(s: &str) -> String {
    // One text for every system: "this machine" is "this Mac" on a Mac (the view's tests hold both).
    s.replace(" on this machine", " on this Mac")
        .lines()
        .map(|l| match l.split_once(" characters (the limit is ") {
            Some((head, rest)) => format!(
                "{}{{n}} characters (the limit is {rest}\n",
                head.trim_end_matches(|c: char| c.is_ascii_digit())
            ),
            None => format!("{l}\n"),
        })
        .collect()
}

/// One pretty document, or NDJSON lines.
fn documents(text: &str) -> Vec<serde_json::Value> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    if let Ok(v) = serde_json::from_str(text) {
        return vec![v];
    }
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("not JSON ({e}): {l}")))
        .collect()
}
