//! What restores left for this daemon (`doze_backup::note`): one that was cut short is undone before anything starts on
//! its half of the data, and one that is in place says which of the project's tasks have run against it.

use crate::Daemon;
use crate::reset_note::real;
use crate::resets_owed::Pace;
use doze_backup::given_up::{self, GivenUp};
use doze_backup::note::{self, Barred, NotBack, Note};
use doze_backup::{Engine, Place, Spot};
use doze_control::Response;
use doze_engine::applied::TaskRecord;
use doze_engine::{Engine as Blocks, Stack};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::Instant;

const LOOKS_EVERY: Duration = Duration::from_millis(200);

/// Which of the places restores write to are this daemon's.
struct Mine {
    home: PathBuf,
    /// What its own project began is its to undo, wherever it is: a shared container's daemon may not be there.
    project: PathBuf,
    clusters: PathBuf,
    containers: Vec<String>,
    /// Only what is about these blocks: `None`: all of the stack's.
    only: Option<Vec<String>>,
}

impl Mine {
    fn of(stack: &Stack, containers: &[Arc<crate::container::ContainerPlanner>]) -> Mine {
        let names = containers.iter().map(|c| c.want().container.clone());
        Mine {
            home: stack.home.clone(),
            project: project_of(stack),
            clusters: stack.data_dir.join("clusters"),
            containers: names.collect(),
            only: None,
        }
    }

    /// The same of `names` alone, whose containers are `containers`. What others restore meanwhile is not waited for.
    fn only(
        self,
        names: &[String],
        containers: &[Arc<crate::container::ContainerPlanner>],
    ) -> Mine {
        Mine {
            containers: containers
                .iter()
                .map(|c| c.want().container.clone())
                .collect(),
            only: Some(names.to_vec()),
            ..self
        }
    }

    fn has(&self, s: &Spot) -> bool {
        match &s.place {
            Place::Folder(at) => match &self.only {
                Some(names) => names.iter().any(|n| *at == self.clusters.join(n)),
                None => at.starts_with(&self.clusters),
            },
            Place::Volume { container, .. } => self.containers.contains(container),
        }
    }

    fn is(&self, n: &Note) -> bool {
        // A shared container's place is another daemon's, and its block is the project's.
        let asked = |s: &Spot| self.only.as_ref().is_none_or(|all| all.contains(&s.block));
        let own = n.is_of(&self.project) && n.spots.iter().any(asked);
        own || n.spots.iter().any(|s| self.has(s))
    }

    /// Undoes each that was cut short here, but for those that could not be before (`not`), and adds to these. Who is at work
    /// on one that is this daemon's too, or was stopped in the middle; `None`: all is done. It blocks, and waits for nobody.
    fn undo(&self, not: &mut Vec<NotBack>, say: &mut dyn FnMut(String)) -> Option<String> {
        let new = |n: &Note| self.is(n) && !not.iter().any(|b| b.note == *n);
        let done = note::finish(&self.home, &Engine::of(&self.home), new, say);
        for one in done {
            match one {
                Ok(n) => say(format!("{} has its old data again", n.blocks().join(", "))),
                Err(back) => {
                    say(back.why.clone());
                    not.push(back);
                }
            }
        }
        note::busy(&self.home, |n| self.is(n))
    }
}

/// Why nothing starts on the data in `folder`, or of `container`, under doze's home `home`: a restore is not done with it.
pub(crate) fn barred(home: &Path, folder: &Path, container: Option<&str>) -> Option<Barred> {
    note::barring(home, |s| is_in(s, folder, container))
}

/// The blocks of this daemon whose old data is being put back now, by whomever: it starts before that is done when it takes
/// long, and another doze may do it.
pub(crate) fn put_back_now(d: &Daemon) -> Vec<String> {
    let stack = d.engine().stack();
    let notes = note::put_back_now(&stack.home);
    if notes.is_empty() {
        return Vec::new();
    }
    let its = |name: &String| {
        let block = d.container(name);
        let container = block.as_ref().map(|p| p.want().container.as_str());
        let folder = stack.cluster_dir(name);
        let spots = notes.iter().flat_map(|n| &n.spots);
        spots.into_iter().any(|s| is_in(s, &folder, container))
    };
    let mut all: Vec<String> = d.engine().snapshot().into_iter().map(|i| i.name).collect();
    all.retain(its);
    all
}

fn is_in(s: &Spot, folder: &Path, container: Option<&str>) -> bool {
    match &s.place {
        Place::Folder(at) => at == folder,
        Place::Volume { container: of, .. } => container == Some(of),
    }
}

/// The same data is about to be deleted by a reset: once the answer is done with, no restore that was cut short puts the old
/// back any more, over what comes to be there after.
///
/// # Errors
/// A restore of it is under way.
pub(crate) fn giving_up(
    home: &Path,
    folder: &Path,
    container: Option<&str>,
) -> Result<GivenUp, String> {
    given_up::given_up(home, |s| is_in(s, folder, container))
}

/// Before anything starts in a daemon: what was cut short is undone, for as long as the stack can wait, and then behind
/// it, with the block it is about not starting. Whoever started the daemon gives up on one that says nothing for a while, so
/// what is waited for is said, with each wait.
pub(crate) async fn at_start(
    e: &Blocks,
    containers: &[Arc<crate::container::ContainerPlanner>],
    pace: Pace,
    say: &mut (dyn FnMut(String) + Send),
) {
    let mine = Mine::of(&e.stack(), containers);
    let (tell, mut lines) = tokio::sync::mpsc::unbounded_channel();
    // What it does now, for whoever waits.
    let now = Arc::new(Mutex::new(String::new()));
    let doing = now.clone();
    let changes = e.clone();
    let mut undone = doze_os::task::apart("restore", move || {
        let mut said = |line: String| {
            crate::lock(&doing).clone_from(&line);
            // Nobody waits any longer: it goes to the log all the same.
            if let Err(line) = tell.send(line) {
                crate::say::say(format_args!("{}", line.0));
            }
        };
        let mut not = Vec::new();
        while let Some(who) = mine.undo(&mut not, &mut said) {
            *crate::lock(&doing) = who;
            // Whoever has it may be killed too.
            std::thread::sleep(LOOKS_EVERY);
        }
        // Whoever looks at the stack was told that this goes on.
        changes.nudge();
    });
    let from = Instant::now();
    let (end, mut next) = (from + pace.within, from + pace.say_every);
    loop {
        tokio::select! {
            biased;
            Some(line) = lines.recv() => say(line),
            _ = &mut undone => break,
            () = tokio::time::sleep_until(end) => {
                let now = crate::lock(&now).clone();
                say(format!("the rest of the stack starts meanwhile: {now}"));
                break;
            }
            () = tokio::time::sleep_until(next) => {
                let now = crate::lock(&now).clone();
                say(format!("still waiting, {}s: {now}", from.elapsed().as_secs()));
                next += pace.say_every;
            }
        }
    }
    let hears = e.clone();
    let heard = doze_os::task::blocking(move || hear(&hears)).await;
    for why in heard.unwrap_or_default() {
        say(why);
    }
}

/// The same while the daemon runs, once whoever had `names` held is gone: why what was not undone was not. What others
/// restore is neither waited for nor touched.
pub(crate) async fn settle(
    d: &Daemon,
    names: &[String],
    containers: &[Arc<crate::container::ContainerPlanner>],
) -> Vec<String> {
    let mine = Arc::new(Mine::of(&d.engine().stack(), &[]).only(names, containers));
    let mut not = Vec::new();
    let mut problems = loop {
        let its = mine.clone();
        // A thread for each look, not for the wait.
        let look = doze_os::task::apart("restore", move || {
            let busy = its.undo(&mut not, &mut |l| crate::say::say(format_args!("{l}")));
            (busy, not)
        });
        let (busy, so_far) = match look.await {
            Ok(look) => look,
            Err(why) => break vec![why],
        };
        if busy.is_none() {
            break so_far.into_iter().map(|b| b.why).collect();
        }
        not = so_far;
        tokio::time::sleep(LOOKS_EVERY).await;
    };
    problems.extend(heard(d).await);
    problems
}

async fn heard(d: &Daemon) -> Vec<String> {
    let e = d.engine().clone();
    let heard = d.heavy(move || hear(&e)).await;
    heard.unwrap_or_else(|why| vec![why])
}

/// The `restored` op: a restore is in place, and which of the project's tasks have run is to be known.
pub(crate) async fn restored(d: &Daemon) -> Response {
    match heard(d).await.as_slice() {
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
            // From its text: the reader of a record from a file is there already.
            let text = serde_json::to_vec(rec).unwrap_or_default();
            let rec: Option<TaskRecord> = serde_json::from_slice(&text).unwrap_or_default();
            e.record_task(task, rec).map_err(|err| err.to_string())?;
        }
        Ok(())
    })
}
