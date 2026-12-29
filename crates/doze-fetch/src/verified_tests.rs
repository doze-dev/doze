//! An archive fetched from a `file://` URL: checked, cached, held to its pin, and refused when it was tampered with.

use super::*;
use crate::archive::tests::targz;

#[test]
fn a_build_is_fetched_verified_cached_and_held_to_its_pin() {
    let d = std::env::temp_dir().join(format!("doze-fetch-verified-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let a = targz(&[("bin/viewdb-server", b"#!", true)]);
    let sha = signed::sha256_hex(&a);
    let served = d.join("viewdb-9.1.1.tar.gz");
    std::fs::write(&served, &a).unwrap();
    let url = format!("file://{}", served.display());
    let get = |to: &str, expected: Option<&str>| {
        let want = Want {
            manifest_sha: &sha,
            sig: "",
            expected,
            key: None,
        };
        download(&url, &d.join(to), "viewdb 9.1.1", &want, |_| {})
    };
    let (bin, digest) = get("home/9.1.1", None).unwrap();
    assert!(bin.join("viewdb-server").exists());
    assert_eq!(digest, format!("sha256:{sha}"));
    let err = get("home/9.1.1", Some("sha256:00")).unwrap_err();
    assert!(err.contains("but the lock pins sha256:00"), "{err}");
    std::fs::write(&served, targz(&[("bin/evil", b"x", true)])).unwrap();
    let err = get("home2/9.1.1", None).unwrap_err();
    assert!(err.starts_with("checksum mismatch"), "{err}");
    let _ = std::fs::remove_dir_all(&d);
}

/// An https manifest may not point at a file on this machine; a local one may.
#[test]
fn a_remote_manifest_may_not_name_a_local_file() {
    let err =
        local_only_from_local("file:///etc/passwd", "https://mirror.example/viewdb").unwrap_err();
    assert!(err.contains("may not point at a file"), "{err}");
    for base in ["file:///srv/mirror/viewdb", "/srv/mirror/viewdb"] {
        assert_eq!(
            local_only_from_local("file:///srv/a.tgz", base).as_deref(),
            Ok("file:///srv/a.tgz")
        );
    }
    assert!(local_only_from_local("https://cdn.example/a.tgz", "https://mirror.example").is_ok());
}

/// Another doze has the build: who waits hears which one, and does not wait for one that was suspended.
#[cfg(unix)]
#[test]
fn a_build_that_another_doze_downloads_is_waited_for_and_said() {
    static SAID: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let d = tempfile::tempdir().unwrap();
    let content = d.path().join("tool");
    let held = lock_build(&content, "tool", |_| {}).unwrap();
    let after = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        drop(held);
    });
    lock_build(&content, "tool", |s| {
        SAID.lock().unwrap().push(s.to_owned())
    })
    .unwrap();
    after.join().unwrap();
    let me = std::process::id();
    let said = format!("still downloading tool: another doze (pid {me}) is at it (0s so far)");
    assert_eq!(*SAID.lock().unwrap(), [said]);
}

/// A tmp left beside a build that is already cached is swept when the build is used.
#[test]
fn a_tmp_beside_a_cached_build_is_swept() {
    let d = std::env::temp_dir().join(format!("doze-fetch-sweep-{}", std::process::id()));
    let content = d.join("viewdb/9.1.1-x");
    std::fs::create_dir_all(content.join("bin")).unwrap();
    std::fs::write(content.join("bin/viewdb-server"), b"#!").unwrap();
    let tmp = d.join("viewdb/9.1.1-x.tmp4242");
    std::fs::create_dir_all(&tmp).unwrap();
    let (bin, _) = cached(&content, "viewdb", None).unwrap();
    assert_eq!(bin, content.join("bin"));
    assert!(!tmp.exists());
    let _ = std::fs::remove_dir_all(&d);
}
