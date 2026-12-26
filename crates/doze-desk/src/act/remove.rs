//! Taking a stack out of doze (Go `serve.remove`), running or not, whatever is left of its folder: its daemon is
//! stopped by its pid (so a deleted folder is no obstacle), its record and stale control files go. Its folder, doze.hcl
//! and data stay where they are; opening the folder again brings it back, with its data.
//!
//! Go also forgets the domain routes the stack claimed; that is the names daemon's, and waits for its Rust port: a
//! route left behind shows in Settings › Machine as left behind, and `doze doctor` names it.

use doze_daemon::state_folder::{self, Runs};

use super::failure::Failure;
use crate::StackKey;

/// Removes the stack `key`, named `name`. Blocks while its daemon stops: it is given what `doze down` gives it.
pub fn remove(key: &StackKey, name: &str) -> Result<String, Failure> {
    let failed = |line: String, problem: String| Failure {
        what: format!("Removing {name} failed"),
        lines: vec![line],
        problem,
        ..Failure::default()
    };
    match state_folder::runs(key.dir()) {
        Runs::Nothing => {}
        Runs::Daemon { pid, mark } => {
            // The daemon stops its services as it exits.
            let left = state_folder::stop(key.dir(), (pid, &mark), &mut |_| {}).map_err(|why| {
                let line = format!("its daemon did not stop ({why}); try doze down in its folder");
                failed(line, format!("its daemon (pid {pid}) did not stop"))
            })?;
            if !left.is_empty() {
                let pids: Vec<String> = left.iter().map(u32::to_string).collect();
                let problem = format!(
                    "its daemon stopped and left pid {} running",
                    pids.join(", ")
                );
                return Err(failed(problem.clone(), problem));
            }
        }
        Runs::Somebody => {
            let problem = "its daemon could not be proven to be one doze started".to_owned();
            let line = format!("{problem}, so nothing was stopped; try doze down in its folder");
            return Err(failed(line, problem));
        }
    }
    for f in [key.record(), key.socket(), key.pid_file()] {
        let _ = std::fs::remove_file(f);
    }
    Ok(format!(
        "removed {name} from doze; its folder and data are still on disk, and opening the folder brings it back"
    ))
}

#[cfg(test)]
mod tests {
    use super::remove;
    use crate::StackKey;

    #[test]
    fn a_stopped_stack_loses_its_record_and_keeps_its_folder() {
        let home = tempfile::tempdir().unwrap();
        let key = StackKey::new(home.path().join("projects/acme-1"));
        std::fs::create_dir_all(key.run_dir()).unwrap();
        std::fs::write(key.record(), "{}").unwrap();
        std::fs::write(key.pid_file(), "999999999\n").unwrap();
        let said = remove(&key, "acme").unwrap();
        assert!(said.starts_with("removed acme from doze"));
        assert!(!key.record().exists() && !key.pid_file().exists());
        assert!(key.dir().exists());
    }
}
