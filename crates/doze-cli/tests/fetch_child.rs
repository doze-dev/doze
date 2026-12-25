//! `doze __fetch` as the daemon uses it: a child per request (`ChildDownloads`), one JSON line each way, against a
//! registry and a file on disk; a failure comes back as words, not as a dead child.

use doze_fetch::child::{ChildDownloads, Request};

const DOZE: &str = env!("CARGO_BIN_EXE_doze");

struct Dir(std::path::PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn a_child_fetches_a_download_and_says_why_a_module_failed() {
    let d = Dir(std::env::temp_dir().join(format!("doze-cli-fetch-{}", std::process::id())));
    std::fs::create_dir_all(&d.0).unwrap();
    let tool = d.0.join("tool");
    std::fs::write(&tool, "#!/bin/sh\n").unwrap();
    let child = ChildDownloads {
        program: DOZE.into(),
        args: vec![],
        env: vec![
            ("DOZE_HOME".into(), d.0.join("home").display().to_string()),
            (
                "DOZE_REGISTRY".into(),
                d.0.join("no-registry").display().to_string(),
            ),
        ],
    };
    let r = child
        .ask(&Request::Download {
            url: format!("file://{}", tool.display()),
            expected_sha: None,
        })
        .await
        .unwrap();
    assert_eq!(r.error, None);
    assert!(std::path::Path::new(&r.bin_dir).join("tool").exists());
    let r = child
        .ask(&Request::Module {
            source: "doze/viewdb".into(),
            majors: vec![],
            lock: None,
            persist: false,
        })
        .await
        .unwrap();
    let err = r.error.unwrap_or_default();
    assert!(err.starts_with("fetching module index"), "{err}");
}

/// One request to a `__fetch` child with its home and registry under `dir`: its reply and its log (stderr).
#[allow(clippy::unwrap_used)]
fn ask(dir: &std::path::Path, req: &str) -> (String, String) {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new(DOZE)
        .arg("__fetch")
        .env("DOZE_HOME", dir.join("home"))
        .env("DOZE_REGISTRY", dir.join("no-registry"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(format!("{req}\n").as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// A module not pinned and cached here: the registry is asked (here one with nothing in it), and that is said with its
/// end, because a daemon on a fresh doze home does it before it serves, and `up` waits for it while it goes on.
#[test]
fn a_child_says_a_module_fetch_on_its_log() {
    let d = Dir(std::env::temp_dir().join(format!("doze-cli-fetch-mod-{}", std::process::id())));
    std::fs::create_dir_all(&d.0).unwrap();
    let (reply, log) = ask(
        &d.0,
        r#"{"op":"module","source":"viewdb","majors":["9"],"lock":null,"persist":false}"#,
    );
    assert!(reply.contains("error"), "{reply}");
    let (start, end) = log.split_once('\n').unwrap();
    assert_eq!(
        start,
        format!(
            "doze: fetching module doze/viewdb from {}…",
            d.0.join("no-registry").display()
        )
    );
    assert!(end.starts_with("doze: download failed after "), "{log}");
    assert_eq!(doze_fetch::child::busy(start), Some(true));
    assert_eq!(doze_fetch::child::busy(end.trim_end()), Some(false));
}

/// The child says a download as it starts, on its stderr: the daemon's log, which `doze up` relays while a service
/// wakes (a large one takes a minute and more; `up` said nothing meanwhile). Only what is not on this machine yet.
#[test]
fn a_child_says_a_download_on_its_log() {
    let d = Dir(std::env::temp_dir().join(format!("doze-cli-fetch-log-{}", std::process::id())));
    std::fs::create_dir_all(&d.0).unwrap();
    let tool = d.0.join("tool");
    std::fs::write(&tool, "#!/bin/sh\n").unwrap();
    let url = format!("file://{}", tool.display());
    let req = serde_json::json!({"op": "download", "url": url, "expected_sha": null}).to_string();
    let (reply, log) = ask(&d.0, &req);
    assert!(reply.contains("sha256:"), "{reply}");
    // The start and the end: a daemon not yet serving is waited for while a download is under way.
    let (start, end) = log.split_once('\n').unwrap();
    assert_eq!(start, format!("doze: downloading {url}…"));
    assert!(end.starts_with("doze: download done in "), "{log}");
    assert_eq!(doze_fetch::child::busy(start), Some(true));
    assert_eq!(doze_fetch::child::busy(end.trim_end()), Some(false));
    // Already on this machine: nothing is downloaded, and nothing said.
    let (reply, log) = ask(&d.0, &req);
    assert!(reply.contains("sha256:"), "{reply}");
    assert_eq!(log, "");
}
