//! A second folder with a stack of the same name, a clone or a worktree, while the first one runs. Where both fix a port,
//! the second can only half start, and its tasks would run meanwhile on the databases they share, which hold the
//! first one's data. So it is refused before anything of it starts, with the folder that runs.

use crate::cmd::clashes::{self, Claim};
use crate::diag::{Diagnostic, ids};
use crate::stack::Stack;
use doze_config::Config;
use std::path::{Path, PathBuf};

/// Refuses to start `stack` while its twin runs.
pub(crate) fn refuse(home: &Path, stack: &Stack, cfg: &Config) -> Result<(), Diagnostic> {
    match running(home, cfg, &[stack.key.dir()]) {
        Some((theirs, both)) => Err(said(&cfg.stack(), (&theirs, Path::new(&cfg.dir)), &both)),
        None => Ok(()),
    }
}

/// The folder of another stack with the name of `cfg` that runs, and the port that both fix. The state folders `own` are not
/// another's.
pub(crate) fn running(home: &Path, cfg: &Config, own: &[&Path]) -> Option<(PathBuf, Claim)> {
    for other in doze_projects::running(home) {
        if own.contains(&other.key.dir()) {
            continue;
        }
        let Ok(Some(record)) = doze_projects::load(other.key.dir()) else {
            continue;
        };
        let config = PathBuf::from(record.config);
        let Some(theirs) = clashes::read(&config).filter(|c| c.stack() == cfg.stack()) else {
            continue;
        };
        if let Some(both) = shared_port(&clashes::fixed(cfg), &clashes::fixed(&theirs)) {
            return Some((config.parent().unwrap_or(&config).to_path_buf(), both));
        }
    }
    None
}

/// The first port that both fix.
fn shared_port(ours: &[Claim], theirs: &[Claim]) -> Option<Claim> {
    let both = |c: &&Claim| theirs.iter().any(|t| t.port == c.port);
    ours.iter().find(both).cloned()
}

/// To stop the other one is no way out: this one is refused then too, as the other's data is under its name.
pub(crate) fn said(stack: &str, (dir, here): (&Path, &Path), both: &Claim) -> Diagnostic {
    let dir = doze_os::fs::shown(dir);
    let folder = here.file_name().unwrap_or_default().to_string_lossy();
    let name = match doze_detect::slug(&folder) {
        own if own.is_empty() || own == stack => format!("{stack}-2"),
        own => own,
    };
    Diagnostic::new(
        ids::DAEMON_REFUSED,
        format!("another folder runs a stack called {stack}: {dir}"),
    )
    .note(format!(
        "both use 127.0.0.1:{} ({}: {})",
        both.port, both.block, both.why
    ))
    .note("nothing of this one was started, and none of its tasks ran")
    .fix(format!(
        "in the doze.hcl here, give the stack a name of its own (stack = \"{name}\"), and {} another port than {}",
        both.block, both.port
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_port_both_fix_is_named_with_the_folder_that_runs() {
        let claim = |block: &str, port: u16| Claim {
            stack: "market".into(),
            block: block.into(),
            port,
            why: format!("port = {port}"),
        };
        let ours = [claim("web", 8080), claim("kafka", 29092)];
        let both = shared_port(&ours, &[claim("kafka", 29092)]).unwrap();
        let dirs = (Path::new("/code/market"), Path::new("/code/guests"));
        let d = said("market", dirs, &both);
        assert_eq!(
            d.fix.as_deref(),
            Some(
                "in the doze.hcl here, give the stack a name of its own (stack = \"guests\"), and kafka another port than 29092"
            )
        );
        let same = (Path::new("/code/market"), Path::new("/try/market"));
        let fix = said("market", same, &both).fix.unwrap();
        assert!(fix.contains("stack = \"market-2\""), "{fix}");
        assert_eq!(
            d.message,
            "another folder runs a stack called market: /code/market"
        );
        assert!(
            d.notes
                .concat()
                .contains("127.0.0.1:29092 (kafka: port = 29092)")
        );
        assert_eq!(shared_port(&ours, &[claim("kafka", 29093)]), None);
    }
}
