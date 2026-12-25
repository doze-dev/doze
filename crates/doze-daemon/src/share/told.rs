//! Which shared containers a project uses, told to the daemon that runs them (`share.keep`): it lets the project go from
//! every other, so that the ones left may change it. Told at each start of the project's daemon, and as soon as that daemon
//! is there.
//!
//! One that is let go of is told at once: before `doze up` and `doze down` are back, with that daemon started when it does
//! not run. Whoever asks next is not refused for a project that uses it no more.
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

/// How often a goodbye that could not be said is tried again.
const AGAIN: Duration = Duration::from_secs(60);
/// How long a project's start waits for its goodbye to be taken, which goes on after that.
const AT_ONCE: Duration = Duration::from_secs(10);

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
        let (file, uses) = (file(run), uses(cfg));
        let before = read(&file);
        let maybe: Names = before.union(&uses).cloned().collect();
        if maybe != before {
            write(&file, &maybe)?;
        }
        Ok(Told {
            file,
            project: project(cfg),
            uses,
            owed: Mutex::new((!maybe.is_empty()).then_some(maybe)),
        })
    }

    /// Whether there is something to tell.
    pub(super) fn owed(&self) -> bool {
        crate::lock(&self.owed).is_some()
    }

    /// Whether there is one that it uses no more.
    fn lets_go(&self) -> bool {
        let owed = crate::lock(&self.owed);
        owed.as_ref().is_some_and(|o| !o.is_subset(&self.uses))
    }

    /// Tells it to the daemon that is there. None is started for it, but to be told of one that is let go of.
    ///
    /// # Errors
    /// There is none, or it did not take it.
    pub(super) async fn tell(&self, hidden: &Hidden) -> Result<(), String> {
        if !self.owed() {
            return Ok(());
        }
        let (hidden, project) = (hidden.clone(), self.project.clone());
        let names: Vec<String> = self.uses.iter().cloned().collect();
        let start = self.lets_go();
        apart(move || {
            if start {
                return hidden.keep(&project, &names);
            }
            let c = hidden.there()?;
            c.share_keep(project, names).map_err(|e| e.to_string())
        })
        .await?;
        crate::lock(&self.owed).take();
        if let Err(e) = write(&self.file, &self.uses) {
            // Told once more at the next start, which does no harm.
            super::hidden::say(&format!("{}: {e}", self.file.display()));
        }
        Ok(())
    }

    /// Says goodbye to those that are let go of, before the project's daemon answers anybody.
    pub(crate) async fn settle(&self, hidden: &Hidden) {
        if !self.lets_go() {
            return;
        }
        let why = match tokio::time::timeout(AT_ONCE, self.tell(hidden)).await {
            Ok(Ok(())) => return,
            Ok(Err(why)) => why,
            Err(_) => format!("no answer within {AT_ONCE:?}"),
        };
        super::hidden::say(&format!(
            "letting go of what this project uses no more is tried again: {why}"
        ));
    }

    /// The same for a project that uses none, until it is taken.
    pub(super) async fn goodbye(&self, hidden: &Hidden) {
        while self.tell(hidden).await.is_err() {
            tokio::time::sleep(AGAIN).await;
        }
    }
}

/// What the stack `cfg` uses no more, and the daemon of the shared containers was not told yet. `data` is its state folder.
#[must_use]
pub fn owed_goodbye(data: &Path, cfg: &Config) -> Vec<String> {
    let before = read(&file(&RunDir::of(data)));
    before.difference(&uses(cfg)).cloned().collect()
}

/// Tells it, while no daemon of the stack runs: the one of the doze home `home`, started as `exe`, a doze of `version`,
/// when it does not run. Nothing is asked or started when nothing is owed. Blocks.
///
/// # Errors
/// It could not be told, in words; it is still owed then.
pub fn say_goodbye(
    data: &Path,
    cfg: &Config,
    (home, exe, version): (&Path, PathBuf, &str),
) -> Result<(), String> {
    if owed_goodbye(data, cfg).is_empty() {
        return Ok(());
    }
    let (file, uses) = (file(&RunDir::of(data)), uses(cfg));
    let names: Vec<String> = uses.iter().cloned().collect();
    Hidden::of(home, exe, version).keep(&project(cfg), &names)?;
    let left: Names = read(&file).intersection(&uses).cloned().collect();
    write(&file, &left).map_err(|e| format!("{}: {e}", file.display()))
}

fn file(run: &RunDir) -> PathBuf {
    run.path().join("shares-told.json")
}

fn project(cfg: &Config) -> ShareProject {
    ShareProject {
        name: cfg.stack(),
        dir: cfg.dir.clone(),
    }
}

/// The names of the shared containers that `cfg` uses.
fn uses(cfg: &Config) -> Names {
    let blocks = cfg.instances.iter().filter(|i| i.enabled);
    let names = blocks.filter_map(|i| i.shared().map(|s| s.name.clone()));
    names.collect()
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
