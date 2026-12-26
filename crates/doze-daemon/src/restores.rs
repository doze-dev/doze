//! What restores left for this daemon (`doze_backup::note`): one that was cut short is undone before anything starts on
//! its half of the data, and one that is in place says which of the project's tasks have run against it.

use crate::Daemon;
use crate::reset_note::real;
use doze_backup::note::{self, Barred, Note};
use doze_backup::{Engine, Place, Spot};
use doze_control::Response;
use doze_engine::applied::TaskRecord;
use doze_engine::{Engine as Blocks, Stack};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// How long the rest of a stack waits at its start for one that is undone.
const WITHIN: Duration = Duration::from_secs(30);

const LOOKS_EVERY: Duration = Duration::from_millis(200);

/// Which of the places restores write to are this daemon's.
struct Mine {
    home: PathBuf,
    /// What its own project began is its to undo, wherever it is: a shared container's daemon may not be there.
    project: PathBuf,
    clusters: PathBuf,
    containers: Vec<String>,
}

impl Mine {
    fn of(stack: &Stack, containers: &[Arc<crate::container::ContainerPlanner>]) -> Mine {
        let names = containers.iter().map(|c| c.want().container.clone());
        Mine {
            home: stack.home.clone(),
            project: project_of(stack),
            clusters: stack.data_dir.join("clusters"),
            containers: names.collect(),
        }
    }

    fn has(&self, s: &Spot) -> bool {
        match &s.place {
            Place::Folder(at) => at.starts_with(&self.clusters),
            Place::Volume { container, .. } => self.containers.contains(container),
        }
    }

    /// Undoes each that was cut short here, and waits for one that another daemon undoes. It blocks.
    fn undo(&self, say: &mut dyn FnMut(String)) -> Vec<String> {
        let mine = |n: &Note| n.project == self.project || n.spots.iter().any(|s| self.has(s));
        let mut not = Vec::new();
        let mut done = note::finish(&self.home, &Engine::of(&self.home), mine, say);
        while note::busy(&self.home, mine) {
            std::thread::sleep(LOOKS_EVERY);
            // Whoever had it may have been killed too.
            done.extend(note::finish(&self.home, &Engine::of(&self.home), mine, say));
        }
        for one in done {
            match one {
                Ok(n) => say(format!("{} has its old data again", n.blocks().join(", "))),
                Err(why) => {
                    say(why.clone());
                    not.push(why);
                }
            }
        }
        not
    }
}

/// Why nothing starts on the data in `folder`, or of `container`, under doze's home `home`: a restore is not done with it.
pub(crate) fn barred(home: &Path, folder: &Path, container: Option<&str>) -> Option<Barred> {
    note::barring(home, |s| is_in(s, folder, container))
}

fn is_in(s: &Spot, folder: &Path, container: Option<&str>) -> bool {
    match &s.place {
        Place::Folder(at) => at == folder,
        Place::Volume { container: of, .. } => container == Some(of),
    }
}

/// The same data is about to be deleted by a reset, which is written down already: no restore that was cut short puts the
/// old back any more, over what comes to be there after.
///
/// # Errors
/// A restore of it is under way, or its note cannot be written.
pub(crate) fn given_up(home: &Path, folder: &Path, container: Option<&str>) -> Result<(), String> {
    note::strike(home, |s| is_in(s, folder, container))
}

/// Before anything starts in a daemon: what was cut short is undone, for as long as the stack can wait, and then behind
/// it, with the block it is about not starting.
pub(crate) async fn at_start(e: &Blocks, containers: &[Arc<crate::container::ContainerPlanner>]) {
    let mine = Mine::of(&e.stack(), containers);
    let undone = doze_os::task::blocking(move || {
        mine.undo(&mut |line| crate::say::say(format_args!("{line}")));
    });
    if tokio::time::timeout(WITHIN, undone).await.is_err() {
        crate::say::say(format_args!(
            "putting old data back takes long: the rest of the stack starts without it"
        ));
    }
    let e = e.clone();
    let heard = doze_os::task::blocking(move || hear(&e)).await;
    for why in heard.unwrap_or_default() {
        crate::say::say(format_args!("{why}"));
    }
}

/// The same while the daemon runs, once whoever restored is gone: why what was not undone was not.
pub(crate) async fn settle(d: &Daemon) -> Vec<String> {
    let mine = Mine::of(&d.engine().stack(), &d.inner.containers.now());
    let e = d.engine().clone();
    let settled = d.heavy(move || {
        let mut not = mine.undo(&mut |line| crate::say::say(format_args!("{line}")));
        not.extend(hear(&e));
        not
    });
    settled.await.unwrap_or_else(|why| vec![why])
}

/// The `restored` op.
pub(crate) async fn restored(d: &Daemon) -> Response {
    match settle(d).await.as_slice() {
        [] => Response {
            ok: true,
            ..Response::default()
        },
        not => crate::unary::failed(&not.join(". "), ""),
    }
}

/// The folder of the project, as a note names it.
fn project_of(stack: &Stack) -> PathBuf {
    let project = stack.state_file.parent().and_then(Path::parent);
    real(project.unwrap_or(Path::new("")))
}

/// The project's record of its tasks is what each restore that is in place says of them. What could not be recorded is
/// said, and its note stays until it can.
fn hear(e: &Blocks) -> Vec<String> {
    let stack = e.stack();
    note::take_placed(&stack.home, &project_of(&stack), |n| {
        for (task, rec) in &n.tasks {
            // What does not read is as if it had never run: it then runs again.
            let rec: Option<TaskRecord> = serde_json::from_value(rec.clone()).unwrap_or_default();
            e.record_task(task, rec).map_err(|err| err.to_string())?;
        }
        Ok(())
    })
}
