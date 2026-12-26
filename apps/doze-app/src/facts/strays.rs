//! What a daemon that was killed left running: its engines and apps. That asks for no decision by a person, as doze has a
//! record of each with what proves it, and no daemon of that stack is there. The stack's next start stops them, as does
//! `doze down`; here they are stopped for a stack that nobody starts again, once two looks in a row found the same ones.

use std::path::PathBuf;

use doze_daemon::ctl::{RunDir, StackLock};
use doze_daemon::state_folder::{Runs, runs};
use doze_desk::settings::leftovers::Machine;

/// The state folder of each such stack, and the pids.
pub(super) type Strays = Vec<(PathBuf, Vec<u32>)>;

/// Looks at `m`, stops those that `before` has too, and says which are new. It blocks while they stop.
pub(super) fn sweep(m: &Machine, before: &Strays) -> Strays {
    let mut new = Vec::new();
    for dir in m.dirs.iter().map(|d| &d.dir) {
        // A daemon that starts has the lock before anything else, and stops them itself.
        if runs(dir) != Runs::Nothing {
            continue;
        }
        let pids = doze_daemon::leftovers_now(dir);
        if pids.is_empty() {
            continue;
        }
        let of = (dir.to_path_buf(), pids);
        if !before.contains(&of) {
            new.push(of);
            continue;
        }
        // Somebody starts or stops it now, who then stops them. While they end here a start of the stack waits, and is not
        // refused for a daemon that is none.
        let _turn = match StackLock::try_take(&RunDir::of(dir)) {
            Ok(Some(turn)) => turn,
            Ok(None) => continue,
            Err(why) => {
                log::warn!("{}: {why}", dir.display());
                continue;
            }
        };
        // Under the lock of a daemon too, and nothing that it cannot prove.
        match doze_daemon::stop_leftovers(dir, &mut |said| log::info!("{said}")) {
            Ok(said) => log::info!("{}: {}", dir.display(), said.unwrap_or_default()),
            Err(why) => log::warn!("{}: {why}", dir.display()),
        }
    }
    new
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use doze_desk::settings::leftovers::StateDir;
    use std::process::{Child, Command};

    struct Kept {
        dir: tempfile::TempDir,
        app: Child,
    }

    impl Drop for Kept {
        fn drop(&mut self) {
            let _ = self.app.kill();
            let _ = self.app.wait();
        }
    }

    /// A state folder with the record of a process that runs, as an engine writes it; `mark` in place of its own.
    fn kept(mark: Option<&str>) -> Kept {
        let dir = tempfile::tempdir().unwrap();
        let app = Command::new("sleep").arg("60").spawn().unwrap();
        let its = doze_os::identity::mark(app.id()).unwrap();
        let run = dir.path().join("run");
        std::fs::create_dir_all(&run).unwrap();
        let record = format!(
            "{}\n0\nterm 5000\nmark {}\n",
            app.id(),
            mark.unwrap_or(&its)
        );
        std::fs::write(run.join("backend-api.pid"), record).unwrap();
        Kept { dir, app }
    }

    fn machine(k: &Kept) -> Machine {
        let dirs = vec![StateDir {
            dir: k.dir.path().to_path_buf(),
            listed: true,
            ..StateDir::default()
        }];
        Machine {
            dirs,
            ..Machine::default()
        }
    }

    #[test]
    fn they_are_stopped_at_the_second_look_and_by_no_guess() {
        let mut k = kept(None);
        let m = machine(&k);
        let first = sweep(&m, &Vec::new());
        assert_eq!(first, [(k.dir.path().to_path_buf(), vec![k.app.id()])]);
        assert!(
            k.app.try_wait().unwrap().is_none(),
            "one look stops nothing"
        );
        // Its daemon runs, or is on its way up.
        let lock = std::fs::File::create(k.dir.path().join("run/doze.daemon.lock")).unwrap();
        lock.lock().unwrap();
        assert!(sweep(&m, &first).is_empty());
        drop(lock);
        assert!(k.app.try_wait().unwrap().is_none(), "it is that daemon's");
        let up = StackLock::try_take(&RunDir::of(k.dir.path()))
            .unwrap()
            .unwrap();
        assert!(sweep(&m, &first).is_empty());
        assert!(
            k.app.try_wait().unwrap().is_none(),
            "`doze up` has its turn"
        );
        drop(up);
        assert!(sweep(&m, &first).is_empty());
        assert!(k.app.wait().unwrap().code().is_none(), "asked to stop");
    }

    #[test]
    fn another_process_with_the_number_is_left_alone() {
        let mut k = kept(Some("1.1"));
        let m = machine(&k);
        let it = vec![(k.dir.path().to_path_buf(), vec![k.app.id()])];
        assert!(sweep(&m, &it).is_empty());
        assert!(k.app.try_wait().unwrap().is_none());
    }
}
