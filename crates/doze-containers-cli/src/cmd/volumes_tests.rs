//! The volumes' command against the scripted engine: what is asked of it, and what is never asked.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use crate::{Host, Invocation, Io, Terminals};
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;

struct Here(PathBuf);

impl Host for Here {
    fn var(&self, name: &str) -> Option<String> {
        (name == doze_containers_client::place::RUN_VAR).then(|| self.0.display().to_string())
    }
}

struct World {
    dir: PathBuf,
    engine: FakeEngine,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn container(phase: &str) -> Value {
    json!({
        "id": "d".repeat(64), "name": "db", "image": "postgres:18", "phase": phase,
        "image_digest": format!("sha256:{}", "b".repeat(64)), "created_ms": 1,
        "request": {}, "sleep": {"rule": "default"},
    })
}

fn always(op: &str, ok: Value) -> String {
    json!({"on": op, "repeat": true, "frames": [{"ok": ok}]}).to_string()
}

impl World {
    /// An engine with the volume `pgdata`, which the container `db` in this phase uses, and `spare`, which none does.
    fn new(tag: &str, phase: &str) -> World {
        // A socket's path is short.
        let dir = PathBuf::from("/tmp").join(format!("dzc-vol-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let volume = |name: &str, by: &[String]| json!({"name": name, "bytes": 48 << 20, "used_by": by, "anonymous": false, "labels": {}});
        let all = json!([volume("pgdata", &["d".repeat(64)]), volume("spare", &[])]);
        let status =
            json!({"vm": "awake", "footprint_bytes": 0, "running": 0, "version": "0.1.11"});
        let made = volume("fresh", &[]);
        let script = [
            json!({"hello": {"proto": 1, "version": "0.1.11"}}).to_string(),
            always("volume.list", json!({"volumes": all})),
            always("container.list", json!({"containers": [container(phase)]})),
            always("engine.status", json!({"engine": status})),
            always("volume.create", json!({"volume": made})),
            always("volume.remove", json!({"done": {}})),
            always(
                "container.create",
                json!({"container": container("created")}),
            ),
            always("container.attach", json!({"stream": "t.1"})),
            always("container.start", json!({"done": {}})),
            always("container.remove", json!({"done": {}})),
            always("image.remove", json!({"done": {}})),
            json!({"on": "container.inspect", "repeat": true, "frames": [
                {"err": {"code": "not-found", "message": "no such container"}}
            ]})
            .to_string(),
        ];
        let engine = FakeEngine::start(&dir.join("run"), &script.join("\n")).unwrap();
        World { dir, engine }
    }

    fn dzc(&self, args: &[&str]) -> (u8, String, String) {
        let host = Here(self.dir.join("run"));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut io = Io {
            host: &host,
            out: &mut out,
            err: &mut err,
            term: Terminals::default(),
            home: self.dir.join("home"),
            version: "0.1.0",
        };
        let argv = std::iter::once("dzc").chain(args.iter().copied());
        let argv = argv.map(Into::into).collect();
        let code = crate::standalone::main(argv, &Invocation::dzc(), &mut io);
        let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
        (code, text(out), text(err))
    }

    fn asked(&self, op: &str) -> bool {
        self.engine.ops().iter().any(|o| o == op)
    }

    /// Docker's socket: it takes any image, and has one volume, whose tar is `tar`.
    fn docker(&self, tar: Vec<u8>) {
        let at = self.dir.join("run/docker.sock");
        std::fs::remove_file(&at).unwrap();
        let listener = UnixListener::bind(&at).unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut asked = Vec::new();
                let mut buf = [0; 4096];
                // A body ends with an empty chunk; a GET has none.
                while !(asked.ends_with(b"\r\n0\r\n\r\n")
                    || asked.starts_with(b"GET") && asked.ends_with(b"\r\n\r\n"))
                {
                    match stream.read(&mut buf).unwrap() {
                        0 => break,
                        n => asked.extend(&buf[..n]),
                    }
                }
                let body: &[u8] = match asked.starts_with(b"GET") {
                    true => &tar,
                    false => b"",
                };
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
                stream.write_all(head.as_bytes()).unwrap();
                stream.write_all(body).unwrap();
            }
        });
    }
}

#[test]
fn the_list_says_each_ones_size_and_what_uses_it() {
    let w = World::new("ls", "asleep");
    let (code, out, err) = w.dzc(&["volume"]);
    assert_eq!((code, err.as_str()), (0, "  2 volumes · 96 MB\n"));
    let rows: Vec<Vec<&str>> = out
        .lines()
        .map(|l| l.split_whitespace().collect())
        .collect();
    assert_eq!(rows[1], ["pgdata", "48", "MB", "db"]);
    assert_eq!(rows[2], ["spare", "48", "MB", "nothing"]);
    let (_, out, _) = w.dzc(&["volume", "ls", "-o", "json"]);
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["items"][0]["usedBy"], json!(["db"]));
    assert_eq!(v["items"][0]["kind"], "Volume");
}

#[test]
fn one_is_made_once() {
    let w = World::new("create", "asleep");
    let (code, out, _) = w.dzc(&["volume", "create", "fresh"]);
    assert_eq!((code, out.as_str()), (0, "  ✓ fresh made, and empty\n"));
    let (code, out, _) = w.dzc(&["volume", "create", "spare"]);
    assert_eq!(code, 0);
    assert!(out.contains("was there already"), "{out}");
    let made = w
        .engine
        .ops()
        .iter()
        .filter(|o| *o == "volume.create")
        .count();
    assert_eq!(made, 1);
}

/// Neither one in use nor one with data goes without a word, and of several none goes when one cannot.
#[test]
fn nothing_is_removed_before_what_is_lost_was_said() {
    let w = World::new("rm", "asleep");
    let (code, _, err) = w.dzc(&["volume", "rm", "-y", "spare", "pgdata"]);
    assert_eq!(code, 1);
    assert!(err.contains("pgdata is used by db, so it stays"), "{err}");
    let (code, _, err) = w.dzc(&["volume", "rm", "spare"]);
    assert_eq!(code, 9);
    assert!(err.contains("spare holds 48 MB"), "{err}");
    let (code, _, err) = w.dzc(&["volume", "rm", "-y", "nope"]);
    assert_eq!(code, 4, "{err}");
    assert!(!w.asked("volume.remove"));
    let (code, out, _) = w.dzc(&["volume", "rm", "spare", "-y"]);
    assert_eq!((code, out.as_str()), (0, "  · spare removed, 48 MB\n"));
    assert!(w.asked("volume.remove"));
}

/// What `docker cp` would give of a volume with one file, and a link out of it.
fn tar() -> Vec<u8> {
    let mut t = tar::Builder::new(Vec::new());
    let mut h = tar::Header::new_gnu();
    h.set_mode(0o644);
    h.set_size(5);
    t.append_data(&mut h, "data/base/one", &b"words"[..])
        .unwrap();
    let mut h = tar::Header::new_gnu();
    h.set_entry_type(tar::EntryType::Symlink);
    h.set_size(0);
    t.append_link(&mut h, "data/away", "/etc/hosts").unwrap();
    t.into_inner().unwrap()
}

#[test]
fn a_copy_is_a_folder_of_its_own_or_nothing() {
    let w = World::new("cp", "asleep");
    let to = w.dir.join("out/pg");
    let at = to.display().to_string();
    w.docker(tar());
    let (code, out, err) = w.dzc(&["volume", "cp", "pgdata", &at]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(out, format!("  ✓ pgdata copied to {at}, 5 B\n"));
    assert_eq!(std::fs::read(to.join("base/one")).unwrap(), b"words");
    assert!(err.contains("away was left out: it leads out"), "{err}");
    assert!(to.join("away").symlink_metadata().is_err());
    // What is there is not written over.
    let (code, _, err) = w.dzc(&["volume", "cp", "pgdata", &at]);
    assert_eq!(code, 2);
    assert!(err.contains("nothing is written over"), "{err}");
    // One that is cut short leaves nothing.
    let mut cut = tar();
    cut.truncate(cut.len() - 1024);
    w.docker(cut);
    let other = w.dir.join("out/other").display().to_string();
    let (code, _, err) = w.dzc(&["volume", "cp", "pgdata", &other]);
    assert_eq!(code, 1, "{err}");
    let left: Vec<_> = std::fs::read_dir(w.dir.join("out")).unwrap().collect();
    assert_eq!(left.len(), 1, "{left:?}");
}

#[test]
fn a_volume_that_is_being_written_is_not_copied() {
    let w = World::new("cpw", "running");
    let to = w.dir.join("out").display().to_string();
    let (code, _, err) = w.dzc(&["volume", "cp", "pgdata", &to]);
    assert_eq!(code, 1);
    assert!(err.contains("db still runs and uses pgdata"), "{err}");
    assert!(err.contains("fix: dzc stop db"), "{err}");
    assert!(!w.asked("container.create"));
    w.docker(tar());
    let (code, _, err) = w.dzc(&["volume", "cp", "pgdata", &to, "--force"]);
    assert_eq!(code, 0, "{err}");
}
