//! What the app calls left behind, against a real daemon: its project's folder was deleted while it ran. It is listed only
//! under the home whose folder it runs in, asked to stop, waited for, and its data is offered only once nothing runs.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
#[path = "support/setup.rs"]
mod setup;

use doze_cli::Terminals;
use doze_daemon::state_folder::{self, Runs};
use doze_desk::settings::leftovers::{Leftover, find, gather};
use std::path::Path;

/// Stops the daemon if a test failed before it did.
struct Reap(u32);

impl Drop for Reap {
    fn drop(&mut self) {
        if doze_os::process::alive(self.0) {
            let _ = doze_os::process::kill(self.0);
        }
    }
}

fn kinds(home: &Path) -> Vec<&'static str> {
    let of = |l: &Leftover| l.kind;
    find(&gather(home, false)).iter().map(of).collect()
}

#[test]
fn a_daemon_whose_project_was_deleted_is_stopped_and_then_its_data_is_offered() {
    if !Path::new("/bin/sh").exists() || !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    // The home comes from the file alone: the environment has another one.
    let elsewhere = sb.root.join("elsewhere");
    host.daemon_exe = Some(fixture::program::wrapped(&sb.root.join("bin"), &elsewhere));
    let (home, saved) = (sb.home(), sb.root.join("saved"));
    let hcl = format!(
        r#"stack = "shop"
home = "{}"

app "cache" {{
  run = "exec 2>/dev/null; trap 'sleep 1; echo saved > {}; exit 0' TERM INT; while :; do (trap '' TERM INT; exec sleep 0.1); done"
}}
"#,
        home.display(),
        saved.display(),
    );
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let key = doze_projects::StackKey::for_config(&home, &sb.project().join("doze.hcl"));
    let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
    let pid = doze_projects::daemon_pid(&key).map(|p| p.pid).unwrap();
    let _reap = Reap(pid);
    assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
    let real = std::fs::canonicalize(sb.project()).unwrap();
    assert_eq!(state_folder::serves(key.dir()), Some(real));
    assert!(kinds(&home).is_empty(), "a listed stack");
    // As `doze run` has it: no record.
    std::fs::remove_file(key.record()).unwrap();
    assert!(kinds(&home).is_empty(), "its project is there");
    let refused = state_folder::delete(&home, key.dir()).unwrap_err();
    assert!(refused.contains("is in use"), "{refused}");
    std::fs::remove_dir_all(sb.project()).unwrap();
    assert_eq!(kinds(&home), ["daemon"]);
    let other = sb.root.join("another home");
    std::fs::create_dir_all(&other).unwrap();
    assert!(kinds(&other).is_empty(), "it is not that home's");

    let Runs::Daemon { pid: runs, mark } = state_folder::runs(key.dir()) else {
        panic!("its daemon is not proven");
    };
    assert_eq!(runs, pid);
    let left = state_folder::stop(key.dir(), (pid, &mark), &mut |_| {});
    assert_eq!(left, Ok(Vec::new()));
    assert!(saved.exists(), "the app had no time to end");
    assert_eq!(kinds(&home), ["state"]);
    assert_eq!(state_folder::delete(&home, key.dir()), Ok(()));
    assert!(kinds(&home).is_empty());
}
