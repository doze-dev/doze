//! Which shared containers a project uses, told to the daemon that runs them (`share.keep`): it lets the project go from
//! every other, so that the ones left may change it. Told at each start of the project's daemon that has something to
//! tell, and as soon as that daemon is there. It is not started to be told that nothing is used.
//!
//! What it may still have this project under is written down in `run/shares-told.json`, before it is asked for the first
//! time and until it was told: a project whose last `shared` was taken out has nothing else that says so.

use super::hidden::{Hidden, apart};
use crate::ctl::RunDir;
use doze_config::Config;
use doze_control::ShareProject;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// How often a daemon that does not run is looked for, by a project that has only a goodbye to say.
const LOOK_EVERY: Duration = Duration::from_secs(60);

type Names = BTreeSet<String>;

/// What a project uses, and what the other daemon may think it uses.
#[derive(Debug)]
pub(crate) struct Told {
    file: PathBuf,
    project: ShareProject,
    uses: Names,
    /// `None` once it was told by this daemon.
    owed: Mutex<Option<Names>>,
}

impl Told {
    /// For the stack `cfg` with the run folder `run`, before it asks for any of them.
    ///
    /// # Errors
    /// It could not be written down.
    pub(crate) fn of(run: &RunDir, cfg: &Config) -> std::io::Result<Told> {
        let file = run.path().join("shares-told.json");
        let blocks = cfg.instances.iter().filter(|i| i.enabled);
        let uses: Names = blocks
            .filter_map(|i| i.shared().map(|s| s.name.clone()))
            .collect();
        let before = read(&file);
        let maybe: Names = before.union(&uses).cloned().collect();
        if maybe != before {
            write(&file, &maybe)?;
        }
        Ok(Told {
            file,
            project: ShareProject {
                name: cfg.stack(),
                dir: cfg.dir.clone(),
            },
            uses,
            owed: Mutex::new((!maybe.is_empty()).then_some(maybe)),
        })
    }

    /// Whether there is something to tell.
    pub(super) fn owed(&self) -> bool {
        crate::lock(&self.owed).is_some()
    }

    /// Tells it to the daemon that is there. `false`: there is none, or it did not take it.
    pub(super) async fn tell(&self, hidden: &Hidden) -> bool {
        if !self.owed() {
            return true;
        }
        let (hidden, project) = (hidden.clone(), self.project.clone());
        let names: Vec<String> = self.uses.iter().cloned().collect();
        let told = apart(move || {
            let c = hidden.there()?;
            c.share_keep(project, names).map_err(|e| e.to_string())
        });
        if told.await.is_err() {
            return false;
        }
        crate::lock(&self.owed).take();
        if let Err(e) = write(&self.file, &self.uses) {
            // Told once more at the next start, which does no harm.
            super::hidden::say(&format!("{}: {e}", self.file.display()));
        }
        true
    }

    /// The same for a project that uses none, whenever that daemon runs next.
    pub(super) async fn goodbye(&self, hidden: &Hidden) {
        while !self.tell(hidden).await {
            tokio::time::sleep(LOOK_EVERY).await;
        }
    }
}

fn read(file: &Path) -> Names {
    let text = std::fs::read(file).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

fn write(file: &Path, names: &Names) -> std::io::Result<()> {
    if names.is_empty() {
        return match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let text = serde_json::to_vec_pretty(names)?;
    doze_fs::fs::write_durably_private(&doze_fs::fs::RealFs, file, &text)
}
