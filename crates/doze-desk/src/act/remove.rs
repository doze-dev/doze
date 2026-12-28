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
    if state_folder::shared_by_projects(key.dir()) {
        let problem = "it runs the containers that projects share, and is no project's stack";
        return Err(failed(problem.into(), problem.into()));
    }
    match state_folder::runs(key.dir()) {
        Runs::Nothing => {}
        Runs::Daemon { pid, mark } => {
            // The daemon stops its services as it exits.
            let left = state_folder::stop(key.dir(), (pid, &mark), &mut |_| {}).map_err(|why| {
                let line =
                    format!("its daemon did not stop ({why}); doze down in its folder waits on");
                failed(line, format!("its daemon (pid {pid}) did not stop yet"))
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
    state_folder::forget(key.dir()).map_err(|why| failed(why.clone(), why))?;
    Ok(format!(
        "removed {name} from doze; its folder and data are still on disk, and opening the folder brings it back"
    ))
}

#[cfg(test)]
mod tests {
    use super::remove;
    use crate::StackKey;

    /// "Its folder and data stay, and opening the folder brings it back" was said, and its data was offered for deletion a
    /// moment later: an older doze had run it, and its lock did not say where the project is.
    #[test]
    fn the_data_of_a_removed_stack_is_not_left_behind() {
        let tmp = tempfile::tempdir().unwrap();
        let (home, work) = (tmp.path().join("home"), tmp.path().join("shared"));
        std::fs::create_dir_all(&work).unwrap();
        let config = work.join("doze.hcl");
        std::fs::write(&config, "").unwrap();
        let key = StackKey::for_config(&home, &config);
        std::fs::create_dir_all(key.run_dir()).unwrap();
        std::fs::write(key.dir().join("db"), "x").unwrap();
        let record = serde_json::json!({"schema": 1, "config": config});
        std::fs::write(key.record(), record.to_string()).unwrap();
        remove(&key, "shop").unwrap();
        let routes = doze_names::routes::Routes::with_resolver_dir(&home, &tmp.path().join("r"));
        let m = crate::settings::leftovers::gather_with(&routes);
        assert_eq!(m.dirs.len(), 1);
        assert_eq!(crate::settings::leftovers::find(&m), []);
    }

    #[test]
    fn the_containers_that_projects_share_are_no_stack_to_remove() {
        let home = tempfile::tempdir().unwrap();
        let key = doze_projects::shared::key(home.path());
        std::fs::create_dir_all(key.run_dir()).unwrap();
        std::fs::write(key.pid_file(), "999999999\n").unwrap();
        assert!(remove(&key, "shared").is_err());
        assert!(key.pid_file().exists());
    }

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
