use super::*;
use std::io::Write as _;
use std::time::Instant;

struct Scene {
    dir: tempfile::TempDir,
    e: Engine,
}

fn scene() -> Scene {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::builder("t", dir.path().join("data"))
        .build()
        .unwrap();
    Scene { dir, e }
}

impl Scene {
    fn pipe(&self) -> std::path::PathBuf {
        let at = self.dir.path().join("env.pipe");
        let made = std::process::Command::new("mkfifo").arg(&at).status();
        assert!(made.unwrap().success());
        at
    }
}

/// The writer waits, as a password manager does, until somebody reads, and writes in two parts.
#[tokio::test]
async fn a_named_pipe_is_read_to_its_end() {
    let s = scene();
    let at = s.pipe();
    let to = at.clone();
    let writes = std::thread::spawn(move || {
        let mut f = std::fs::OpenOptions::new().write(true).open(to).unwrap();
        f.write_all(b"A=1\nTOK").unwrap();
        std::thread::sleep(Duration::from_millis(200));
        f.write_all(b"EN=x\n").unwrap();
    });
    let vars = read(&s.e, "web", &at).await.unwrap().unwrap();
    writes.join().unwrap();
    assert_eq!(vars.get("A").map(String::as_str), Some("1"));
    assert_eq!(vars.get("TOKEN").map(String::as_str), Some("x"));
}

/// Nobody writes: the thread is free, it is said after a while, and the wait can be ended.
#[tokio::test]
async fn a_pipe_that_nobody_writes_to_is_said_and_can_be_left() {
    let s = scene();
    let at = s.pipe();
    let from = Instant::now();
    let waits = async {
        let _ = read(&s.e, "web", &at).await;
    };
    let hears = async {
        while s.e.doing("web").is_none() {
            assert!(from.elapsed() < Duration::from_secs(10));
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        s.e.doing("web").unwrap().said
    };
    let said = tokio::select! {
        () = waits => panic!("read with nobody writing"),
        said = hears => said,
    };
    assert!(
        from.elapsed() >= SAID_AFTER && said.contains("which is a named pipe"),
        "{said}"
    );
    assert_eq!(s.e.doing("web"), None, "left, and still said");
}

#[tokio::test]
async fn what_is_neither_a_file_nor_a_pipe_is_refused_and_no_line_is_said() {
    let s = scene();
    let why = read(&s.e, "web", s.dir.path()).await.unwrap_err();
    assert!(why.contains("neither a file nor a named pipe"), "{why}");
    assert_eq!(
        read(&s.e, "web", &s.dir.path().join("none")).await,
        Ok(None)
    );
    let at = s.pipe();
    let to = at.clone();
    std::thread::spawn(move || std::fs::write(to, b"SECRET=\xff\xfe\n"));
    let why = read(&s.e, "web", &at).await.unwrap_err();
    assert!(
        why.contains("is not UTF-8 text") && !why.contains("SECRET"),
        "{why}"
    );
}
