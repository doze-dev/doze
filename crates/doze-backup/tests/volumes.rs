//! A container's volumes copied out and put back, against an engine that is scripted: its control socket is the fake every
//! client is tested with, and its Docker socket keeps in memory what is put into each volume.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use doze_backup::manifest::{Block, FORMAT, Manifest, Part};
use doze_backup::opened::Opened;
use doze_backup::replace::replace;
use doze_backup::written::Written;
use doze_backup::{Engine, Place, Spot, copy};
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// What the Docker socket has: the tar of each volume by its name in the block, and how a helper ends.
#[derive(Default)]
struct Docker {
    volumes: BTreeMap<String, Vec<u8>>,
    /// Archives go out without their end, as when a file cannot be read.
    cut: bool,
    exit: i64,
    asked: Vec<String>,
}

struct Fake {
    dir: PathBuf,
    engine: Engine,
    control: FakeEngine,
    docker: Arc<Mutex<Docker>>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn line(op: &str, frame: Value) -> String {
    json!({"on": op, "repeat": true, "frames": [frame]}).to_string()
}

fn view(phase: &str, started: u64) -> Value {
    json!({"ok": {"container": {
        "id": "a".repeat(64), "name": "shop-db", "image": "postgres:18",
        "image_digest": format!("sha256:{}", "b".repeat(64)), "phase": phase, "created_ms": 1,
        "started_ms": started, "request": {}, "sleep": {"rule": "never"},
    }}})
}

/// `looks`: what each look at the block's container finds; the last is every later one's too.
fn fake(tag: &str, looks: &[Value]) -> Fake {
    let dir = PathBuf::from("/tmp").join(format!("dz-vol-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let done = || json!({"ok": {"done": {}}});
    let gone = json!({"err": {"code": "not-found", "message": "no such container"}});
    let mut script = vec![r#"{"hello": {"proto": 1, "version": "0.1.11"}}"#.to_owned()];
    let its = json!({"container": "shop-db"});
    let (last, first) = looks.split_last().unwrap();
    for one in first {
        let l = json!({"on": "container.inspect", "when": its, "frames": [one]});
        script.push(l.to_string());
    }
    let l = json!({"on": "container.inspect", "when": its, "repeat": true, "frames": [last]});
    script.push(l.to_string());
    script.extend([
        line("container.inspect", gone),
        line("container.create", view("created", 0)),
        line("container.attach", json!({"ok": {"stream": "t.1"}})),
    ]);
    for op in [
        "container.remove",
        "container.start",
        "image.remove",
        "volume.remove",
        "volume.create",
    ] {
        script.push(line(op, done()));
    }
    let control = FakeEngine::start(&dir.join("run"), &script.join("\n")).unwrap();
    let at = dir.join("d.sock");
    let listener = UnixListener::bind(&at).unwrap();
    let docker = Arc::new(Mutex::new(Docker::default()));
    let state = docker.clone();
    std::thread::spawn(move || {
        for c in listener.incoming() {
            let state = state.clone();
            std::thread::spawn(move || serve(c.unwrap(), &state));
        }
    });
    let engine = Engine {
        socket: control.socket().to_owned(),
        docker: at,
        who: "a test",
    };
    Fake {
        dir,
        engine,
        control,
        docker,
    }
}

/// One request: a connection is not used again.
fn serve(mut c: UnixStream, state: &Mutex<Docker>) {
    let mut got = Vec::new();
    let mut more = |got: &mut Vec<u8>| {
        let mut b = [0; 4096];
        let n = c.read(&mut b).unwrap_or(0);
        got.extend(&b[..n]);
        n > 0
    };
    let end = |got: &[u8]| got.windows(4).position(|w| w == b"\r\n\r\n");
    while end(&got).is_none() && more(&mut got) {}
    let Some(at) = end(&got) else { return };
    let head = String::from_utf8(got[..at].to_vec()).unwrap();
    let first = head.lines().next().unwrap().to_owned();
    if head.contains("chunked") {
        while !got.ends_with(b"0\r\n\r\n") {
            // It hung up before the end: nothing of it counts.
            if !more(&mut got) {
                return;
            }
        }
    }
    let mut s = state.lock().unwrap();
    s.asked.push(first.clone());
    let body = if first.starts_with("PUT") {
        let tar = dechunked(&got[at + 4..]);
        let name = tar::Archive::new(tar.as_slice())
            .entries()
            .unwrap()
            .next()
            .map(|e| e.unwrap().path().unwrap().into_owned());
        let its = name
            .unwrap()
            .iter()
            .next()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        s.volumes.insert(its, tar);
        Vec::new()
    } else if first.contains("/wait?") {
        format!("{{\"StatusCode\": {}}}\n", s.exit).into_bytes()
    } else if first.starts_with("GET") {
        let its = first.split(' ').nth(1).unwrap().rsplit('/').next().unwrap();
        let mut tar = s.volumes[its].clone();
        if s.cut {
            tar.truncate(tar.len() - 1024 - 512);
        }
        tar
    } else {
        Vec::new()
    };
    let mut out = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
    if !body.is_empty() {
        out.extend(format!("{:x}\r\n", body.len()).bytes());
        out.extend(body);
        out.extend(b"\r\n");
    }
    out.extend(b"0\r\n\r\n");
    let _ = c.write_all(&out);
}

fn dechunked(mut from: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let at = from.windows(2).position(|w| w == b"\r\n").unwrap();
        let size = std::str::from_utf8(&from[..at]).unwrap();
        let n = usize::from_str_radix(size.split(';').next().unwrap(), 16).unwrap();
        if n == 0 {
            return out;
        }
        out.extend(&from[at + 2..at + 2 + n]);
        from = &from[at + 4 + n..];
    }
}

fn tar_of(volume: &str, rows: &str) -> Vec<u8> {
    let mut t = tar::Builder::new(Vec::new());
    let mut h = tar::Header::new_gnu();
    h.set_size(rows.len() as u64);
    h.set_mode(0o600);
    let name = format!("{volume}/base/1");
    t.append_data(&mut h, name, rows.as_bytes()).unwrap();
    t.into_inner().unwrap()
}

fn spots() -> Vec<Spot> {
    let of = |part: &str| Spot {
        block: "db".into(),
        part: part.into(),
        place: Place::Volume {
            name: format!("shop-db-{part}"),
            container: "shop-db".into(),
            labels: BTreeMap::from([("dev.doze.id".to_owned(), "7".to_owned())]),
        },
    };
    vec![of("data"), of("wal")]
}

fn backup(f: &Fake) -> std::io::Result<Opened> {
    let at = f.dir.join("b.tar");
    let _ = std::fs::remove_file(&at);
    let mut to = Written::begin(&at)?;
    let named = |name: &str| Part {
        name: name.into(),
        kind: "volume".into(),
        ..Part::default()
    };
    let mut block = Block {
        name: "db".into(),
        parts: vec![named("data"), named("wal")],
        ..Block::default()
    };
    copy::block(&f.engine, &mut to, &mut block, &spots(), &|| false)?;
    to.finish(&Manifest {
        format: FORMAT,
        blocks: vec![block],
        ..Manifest::default()
    })?;
    Ok(Opened::at(&at).unwrap())
}

fn filled(f: &Fake, rows: &str) {
    let mut d = f.docker.lock().unwrap();
    for v in ["data", "wal"] {
        d.volumes.insert(v.into(), tar_of(v, rows));
    }
}

#[test]
fn volumes_are_copied_and_put_back_as_they_were() {
    let f = fake("back", &[view("exited", 5)]);
    filled(&f, "old");
    let from = backup(&f).unwrap();
    let asked = std::mem::take(&mut f.docker.lock().unwrap().asked);
    assert!(!asked.iter().any(|a| a.contains("/wait?")), "{asked:?}");
    filled(&f, "new");
    let before = f.control.ops().len();
    let out = replace(&f.engine, &from, &spots(), &|| false).unwrap();
    assert!(out.is_empty());
    let d = f.docker.lock().unwrap();
    for v in ["data", "wal"] {
        assert_eq!(d.volumes[v], tar_of(v, "old"));
    }
    // Both emptied and made anew before the first is filled, by one helper that said how it ended.
    let ops: Vec<String> = f.control.ops().split_off(before);
    let of = |op: &str| ops.iter().filter(|o| *o == op).count();
    let counts = ["volume.remove", "volume.create", "container.create"].map(of);
    assert_eq!(counts, [2, 2, 1], "{ops:?}");
    let last = ops.iter().rposition(|o| o == "volume.create");
    assert!(last < ops.iter().position(|o| o == "container.create"));
    assert!(d.asked.iter().any(|a| a.contains("/wait?")));
}

/// The engine ends an archive that it could not finish as it ends a whole one, but for the mark of a tar's end.
#[test]
fn an_archive_the_engine_could_not_finish_is_refused() {
    let f = fake("cut", &[view("exited", 5)]);
    filled(&f, "old");
    f.docker.lock().unwrap().cut = true;
    let why = backup(&f).unwrap_err().to_string();
    assert!(why.contains("not read to its end"), "{why}");
    assert!(!f.dir.join("b.tar").exists() && !f.dir.join("b.tar.part").exists());
}

#[test]
fn data_that_was_not_seen_to_the_disk_is_not_in_place() {
    let f = fake("exit", &[view("exited", 5)]);
    filled(&f, "old");
    let from = backup(&f).unwrap();
    f.docker.lock().unwrap().exit = 137;
    let put = replace(&f.engine, &from, &spots(), &|| false);
    assert!(put.unwrap_err().to_string().contains("137"));
}

#[test]
fn a_container_that_somebody_started_meanwhile_is_no_copy() {
    let again = [view("exited", 5), view("exited", 9)];
    for looks in [&again[..], &[view("running", 5)]] {
        let f = fake("ran", looks);
        filled(&f, "old");
        let why = backup(&f).unwrap_err().to_string();
        assert!(why.contains("somebody started the container"), "{why}");
    }
    // One that is not there, as in a hold that replaces its data, was started by nobody.
    let gone = json!({"err": {"code": "not-found", "message": "no"}});
    let f = fake("none", &[gone]);
    filled(&f, "old");
    backup(&f).unwrap();
}

/// A reset waits for doze's own look into a volume and is refused by a copy, and tells the two apart by this.
#[test]
fn a_look_says_that_it_is_one_and_a_copy_does_not() {
    let f = fake("looks", &[view("asleep", 1)]);
    let at = doze_volume_copy::as_made::At {
        volume: "shop-db-data".into(),
        path: "/data".into(),
    };
    // The image has nothing there, and the volume a file: by the last part of the path that each is asked for with.
    for (its, rows) in [("data", ""), ("0", "rows")] {
        let tar = tar_of(its, rows);
        f.docker.lock().unwrap().volumes.insert(its.into(), tar);
    }
    let _ = doze_volume_copy::as_made::written(&f.engine, "shop-db", &[at], &|| false).unwrap();
    let volume = [("data", "shop-db-data")];
    let copy = doze_volume_copy::mounted::Mounted::of(&f.engine, "shop-db", &volume, &|| false);
    drop(copy.unwrap());
    let made = f.control.seen().into_iter();
    let made = made.filter(|l| l.contains("container.create"));
    let says: Vec<bool> = made.map(|l| l.contains(doze_backup::LOOKS)).collect();
    assert_eq!(says, [true, false]);
}
