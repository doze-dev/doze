#![allow(clippy::unwrap_used)]

use std::io::Write as _;
use std::os::unix::process::CommandExt as _;
use std::process::{Child, Command};

use super::*;
use crate::act::{Cli, StackAction};

/// A process that holds the stack's lock as its daemon does, until it ends, and does `script`.
struct Stood {
    home: tempfile::TempDir,
    key: StackKey,
    daemon: Child,
}

fn stood(script: &str) -> Stood {
    let home = tempfile::tempdir().unwrap();
    let gone = home.path().join("gone");
    let key = StackKey::for_config(home.path(), &gone.join("doze.hcl"));
    std::fs::create_dir_all(key.run_dir()).unwrap();
    let mut lock = std::fs::File::create(key.run_dir().join("doze.daemon.lock")).unwrap();
    lock.lock().unwrap();
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-c", script]).stdin(lock.try_clone().unwrap());
    let daemon = cmd.process_group(0).spawn().unwrap();
    let mark = doze_os::identity::mark(daemon.id()).unwrap();
    write!(lock, "{} {mark}", daemon.id()).unwrap();
    // Time for the shell to set its trap.
    std::thread::sleep(Duration::from_millis(300));
    Stood { home, key, daemon }
}

impl Stood {
    /// Has `action` done through a doze that is not there: whatever stops it is not that one. The daemon is reaped as it
    /// ends, as its own parent would.
    fn does(mut self, action: &StackAction) -> Result<(), Failure> {
        let cli = Cli {
            program: self.home.path().join("no-doze"),
            home: self.home.path().to_owned(),
        };
        let reaps = std::thread::spawn(move || self.daemon.wait().unwrap());
        let gone = self.home.path().join("gone");
        let done = cli.stack(action, ("shop", &gone, &self.key), &mut Vec::new());
        assert!(reaps.is_finished() || done.is_err(), "it still runs");
        reaps.join().unwrap();
        done
    }
}

/// The folder is away: `doze down` could not even begin, and the stack ran on with no way to stop it from the app.
#[test]
fn a_stack_whose_folder_cannot_be_read_is_stopped_through_its_daemon() {
    assert_eq!(stood("exec sleep 60").does(&StackAction::Down), Ok(()));
}
