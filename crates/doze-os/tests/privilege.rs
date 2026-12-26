//! Privilege: a process that goes through `relaunch_unprivileged` ends up unprivileged. The Windows CI runners run
//! elevated, so there this test exercises the restricted-token re-launch for real.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod common;

use common::helper;

async fn run(mode: &str) -> String {
    let out = helper(mode).output().await.unwrap();
    assert!(
        out.status.success(),
        "{mode}: {} {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[tokio::test(flavor = "current_thread")]
async fn after_relaunch_nothing_is_privileged() {
    // Recorded, not asserted: a developer's own session may or may not be elevated.
    eprintln!("this session: {}", run("privilege").await);
    assert_eq!(run("relaunch-privilege").await, "privileged=false");
}

/// `as_person` for a process that is not root changes nothing, whatever the environment says of a sudo. As root, with
/// `DOZE_UNDER_SUDO_UID` naming a user (a throwaway container or VM), the copy is that user, with their groups and home.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn under_sudo_the_program_goes_on_as_the_person() {
    let said = |uid: u32| async move {
        let mut c = helper("as-person");
        c.env("SUDO_UID", uid.to_string())
            .env("SUDO_USER", "somebody")
            .env("HOME", "/root");
        let out = c.output().await.unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let (me, group) = doze_os::privilege::ids().unwrap();
    if me != 0 {
        let out = said(me + 1).await;
        assert!(out.contains(&format!("ids=Some(({me}, {group}))")), "{out}");
        assert!(out.contains("SUDO_USER=somebody"), "{out}");
        return;
    }
    let Some(uid) = std::env::var("DOZE_UNDER_SUDO_UID").ok() else {
        eprintln!("skipped: DOZE_UNDER_SUDO_UID=<uid> runs it");
        return;
    };
    let out = said(uid.parse().unwrap()).await;
    let home = doze_os::privilege::home_of(uid.parse().unwrap()).unwrap();
    for want in [
        format!("ids=Some(({uid}, "),
        format!("HOME={}\n", home.display()),
        "args=[\"as-person\"]".into(),
        "SUDO_UID=\n".into(),
        "SUDO_USER=\n".into(),
    ] {
        assert!(out.contains(&want), "{want}: {out}");
    }
    let name = out.lines().find_map(|l| l.strip_prefix("USER=")).unwrap();
    let id = std::process::Command::new("id")
        .args(["-G", name])
        .output()
        .unwrap();
    let mut groups: Vec<u32> = String::from_utf8_lossy(&id.stdout)
        .split_whitespace()
        .map(|g| g.parse().unwrap())
        .collect();
    groups.sort_unstable();
    assert!(
        out.contains(&format!("groups={groups:?}")),
        "{groups:?}: {out}"
    );
}
