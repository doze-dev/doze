//! What keeps the engine: a copy that is under way, and a restore that is half done.
#![allow(clippy::unwrap_used)]

use super::*;
use std::process::Command;

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn home(tag: &str) -> Home {
    // A name a shell would read otherwise.
    let name = format!("dz copies-{tag} it's $HOME-{}", std::process::id());
    let at = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&at);
    std::fs::create_dir_all(at.join("restores")).unwrap();
    Home(at)
}

#[test]
fn a_copy_that_is_not_done_keeps_the_engine() {
    let h = home("rust");
    let home = &h.0;
    assert!(done(home).is_ok());
    let copy = copying::begin(home).unwrap().unwrap();
    let why = done(home).unwrap_err();
    assert!(why.message.contains("under way"), "{}", why.message);
    drop(copy);
    let note = home.join("restores/2026-01-01-000000-7.json");
    for (text, over) in [
        (r#"{"placed":false}"#, false),
        ("{ garbage", false),
        (r#"{"placed":true}"#, true),
    ] {
        std::fs::write(&note, text).unwrap();
        assert_eq!(done(home).is_ok(), over, "{text}");
    }
    std::fs::write(home.join("restores/people.json"), "mine").unwrap();
    assert!(done(home).is_ok());
}

/// Root's script tells the same, with the shell of the machine (Linux: a Mac has no `flock`, and no such script).
#[test]
fn roots_script_tells_the_same() {
    let run = |script: &str| {
        let ran = Command::new("/bin/sh").args(["-c", script]).output();
        let ran = ran.unwrap();
        let said = String::from_utf8_lossy(&ran.stderr).into_owned();
        (ran.status.code(), said)
    };
    let h = home("sh");
    let home = &h.0;
    let script = guard(&[&home.join("none"), home]) + "echo went >&2\n";
    if cfg!(target_os = "macos") {
        // What cannot be told keeps the engine.
        assert_eq!(run(&format!("PATH=/none; {script}")).0, Some(3));
        return;
    }
    assert_eq!(run(&script), (Some(0), "went\n".to_owned()));
    let copy = copying::begin(home).unwrap().unwrap();
    let (code, said) = run(&script);
    assert!(
        code == Some(3) && said.contains("backup.lock is in use"),
        "{said}"
    );
    drop(copy);
    let part = home.join("backups/shop/x.tar.part");
    std::fs::create_dir_all(part.parent().unwrap()).unwrap();
    let writes = doze_os::fs::lock(&part).unwrap();
    assert_eq!(run(&script).0, Some(3));
    drop(writes);
    let note = home.join("restores/2026-01-01-000000-7.json");
    std::fs::write(&note, r#"{"format":1,"placed":false}"#).unwrap();
    assert_eq!(run(&script).0, Some(3));
    std::fs::write(&note, r#"{"format":1,"placed":true}"#).unwrap();
    std::fs::write(home.join("restores/people.json"), "mine").unwrap();
    assert_eq!(run(&script).0, Some(0));
}
