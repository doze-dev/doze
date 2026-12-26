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
    for other in doze_projects::running(home) {
        if other.key.dir() == stack.key.dir() {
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
            return Err(said(
                &cfg.stack(),
                config.parent().unwrap_or(&config),
                &both,
            ));
        }
    }
    Ok(())
}

/// The first port that both fix.
fn shared_port(ours: &[Claim], theirs: &[Claim]) -> Option<Claim> {
    let both = |c: &&Claim| theirs.iter().any(|t| t.port == c.port);
    ours.iter().find(both).cloned()
}

fn said(stack: &str, dir: &Path, both: &Claim) -> Diagnostic {
    let dir = doze_os::fs::shown(dir);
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
        "doze down in {dir}, then doze up here; or give this one another stack name and other ports in its doze.hcl"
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
        let d = said("market", Path::new("/code/market"), &both);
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
