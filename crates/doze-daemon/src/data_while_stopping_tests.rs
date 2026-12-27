//! The data of an app (no container) asked for while the app is still on its way out: a backup copies it, a restore and a
//! reset replace it, so none of them may begin before its process has written its last.
#![allow(clippy::unwrap_used, clippy::panic)]

use crate::hold::Held;
use crate::{Daemon, StackInfo};
use doze_engine::{Cause, Engine, ProcessSpec, Service};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Told to stop, it writes `told`, and, once there is `go`, its last into its data, and is gone.
const SLOW: &str = "trap 'touch told; while [ ! -e go ]; do sleep 0.02; done; echo last > row; exit 0' TERM; \
                    touch up; while :; do sleep 0.02; done";

fn stack(tag: &str) -> (Daemon, Engine, PathBuf) {
    let dir = std::env::temp_dir().join(format!("dzd-ending-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let spec = ProcessSpec::new(["/bin/sh", "-c", SLOW], &dir);
    let e = Engine::builder("t", &dir)
        .state_file(dir.join("project/.doze/state.json"))
        .service(Service::process("db", spec))
        .build()
        .unwrap();
    let sock = dir.join("run/doze.admin.sock");
    let d = Daemon::at(e.clone(), Default::default(), StackInfo::default(), sock);
    (d, e, dir)
}

async fn until(file: &Path) {
    for _ in 0..1000 {
        if file.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no {}", file.display());
}

/// Who is about to work on the data, and how the app came to be on its way out.
#[derive(Debug, Clone, Copy)]
enum Who {
    Backup,
    Restore,
    Reset,
    /// A `doze off` whose client went away before it ended: off already, and still there.
    BackupAfterOff,
}

/// Comes back once the work on the data could begin.
async fn works(d: Daemon, who: Who) {
    match who {
        Who::Reset => {
            let r = crate::admin::reset(&d, "db", None).await;
            assert!(r.ok, "{}", r.error);
        }
        _ => {
            let replaces = matches!(who, Who::Restore);
            let held = Held::take(&d, &["db".to_owned()], replaces, ("doze, pid 7", "")).await;
            drop(held.map_err(|why| panic!("{why}")));
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nobody_works_on_the_data_of_an_app_that_is_still_ending() {
    let mut early = Vec::new();
    for who in [Who::Backup, Who::Restore, Who::Reset, Who::BackupAfterOff] {
        let (d, e, dir) = stack(&format!("{who:?}"));
        e.wake("db", Cause::Command).await.unwrap();
        until(&dir.join("up")).await;
        let sleeps = {
            let e = e.clone();
            tokio::spawn(async move {
                match who {
                    Who::BackupAfterOff => e.set_off("db", true).await,
                    _ => e.stop("db", Cause::Command).await,
                }
            })
        };
        until(&dir.join("told")).await;
        if matches!(who, Who::BackupAfterOff) {
            sleeps.abort();
        }
        let begins = tokio::spawn(works(d.clone(), who));
        tokio::time::sleep(Duration::from_millis(500)).await;
        if begins.is_finished() {
            early.push(format!("{who:?}"));
        }
        std::fs::write(dir.join("go"), "").unwrap();
        begins.await.unwrap();
        let wrote = dir.join("row").exists();
        assert!(
            wrote || early.last() == Some(&format!("{who:?}")),
            "{who:?}: it had not written its last"
        );
        e.shutdown().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(early.is_empty(), "began while the app still ran: {early:?}");
}
