//! Tasks: a command that runs to its end and records how it went (Go's `runtime/tasks.go`). What decides whether a task
//! runs is here, without I/O; its `inputs` are [`inputs`]; its record is [`crate::applied::TaskRecord`].

pub mod inputs;
pub(crate) mod run;

use crate::applied::TaskRecord;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Duration;

/// A task as the engine runs it (Go's `runspec.TaskSpec`).
#[derive(Debug, Clone, Default)]
pub struct TaskSpec {
    /// Its run line, as argument words (no shell, PLAN.md D14).
    pub run: Vec<String>,
    /// Where it runs, and what its `inputs` are relative to.
    pub dir: PathBuf,
    /// Added to doze's own environment, over its `env_file`.
    pub env: BTreeMap<String, String>,
    /// A dotenv file read at each run (Go's `runspec` reads it per run); one that is not there fails the run before
    /// anything starts.
    pub env_file: Option<PathBuf>,
    /// Globs of the files whose change makes it run again; none: it runs once, and again only after a failure.
    pub inputs: Vec<String>,
    /// Paths (relative to `dir`) the run makes, such as a built program: when one is not there, the task runs again even
    /// though its inputs did not change, so an app that runs what a build task made never starts without it.
    pub outputs: Vec<String>,
    /// Runs only when asked for (`doze task`), never because something needs it.
    pub manual: bool,
    /// How long one run may take; `None`: as long as it takes.
    pub timeout: Option<Duration>,
}

impl TaskSpec {
    /// A task running `argv` in `dir`.
    pub fn new<I: IntoIterator<Item = S>, S: Into<String>>(
        argv: I,
        dir: impl Into<PathBuf>,
    ) -> TaskSpec {
        TaskSpec {
            run: argv.into_iter().map(Into::into).collect(),
            dir: dir.into(),
            ..TaskSpec::default()
        }
    }

    /// Sets its `inputs`.
    pub fn inputs(mut self, globs: &[&str]) -> TaskSpec {
        self.inputs = globs.iter().map(|g| (*g).to_string()).collect();
        self
    }

    /// Sets its `outputs`.
    pub fn outputs(mut self, paths: &[&str]) -> TaskSpec {
        self.outputs = paths.iter().map(|p| (*p).to_string()).collect();
        self
    }

    /// The first of its `outputs` that is not there, as written.
    pub fn missing_output(&self) -> Option<&str> {
        self.outputs
            .iter()
            .find(|o| !self.dir.join(o).exists())
            .map(String::as_str)
    }
}

/// What to watch for a service that asked to be (Go's `watchSets`): its own globs, and the inputs of every task it
/// waits for, through its needs. A restart runs those tasks first, and a task reruns when its inputs changed, so editing
/// a migration restarts the app after the migration ran. One that did not ask to be watched is not.
pub fn watch_sets(
    stack: &crate::stack::Stack,
    svc: &crate::stack::Service,
) -> Vec<crate::watch::Set> {
    if svc.watch.is_empty() {
        return Vec::new();
    }
    let mut sets = svc.watch.clone();
    let mut seen = std::collections::BTreeSet::new();
    let mut todo: Vec<&str> = svc.needs.iter().rev().map(|n| n.name.as_str()).collect();
    while let Some(name) = todo.pop() {
        if !seen.insert(name) {
            continue;
        }
        let Some(dep) = stack.service(name) else {
            continue;
        };
        // A set already watched (a build task whose inputs are the app's own `watch`) is not looked at twice.
        if let crate::stack::Kind::Task(t) = &dep.kind
            && !t.inputs.is_empty()
        {
            let set = crate::watch::Set {
                dir: t.dir.clone(),
                globs: t.inputs.clone(),
            };
            if !sets.contains(&set) {
                sets.push(set);
            }
        }
        todo.extend(dep.needs.iter().rev().map(|n| n.name.as_str()));
    }
    sets
}

/// An instance, for the question which tasks ran against the data of another ([`needing`], [`ran_against`]): those of a
/// stack are its [`crate::Stack::nodes`]. One doze.hcl disables is among them, for it ran against the data all the same,
/// and has to run again when it is enabled.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Node {
    /// What it needs, by name.
    pub needs: Vec<String>,
    /// It is a task.
    pub task: bool,
    /// A task that runs only when asked for.
    pub manual: bool,
}

impl Node {
    /// The node of a service that was declared by itself: what it needs is all in the stack.
    pub fn of(s: &crate::stack::Service) -> Node {
        Node {
            needs: s.needs.iter().map(|n| n.name.clone()).collect(),
            task: matches!(s.kind, crate::stack::Kind::Task(_)),
            manual: matches!(&s.kind, crate::stack::Kind::Task(t) if t.manual),
        }
    }
}

/// Every task that needs `name`, directly or through other tasks. A task that waits for an app is not followed to what
/// the app needs: it ran against the app.
pub fn needing(all: &BTreeMap<String, Node>, name: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut todo = vec![name];
    while let Some(on) = todo.pop() {
        for (who, its) in all.iter().filter(|(_, its)| its.task) {
            if its.needs.iter().any(|n| n == on) && out.insert(who.clone()) {
                todo.push(who);
            }
        }
    }
    out
}

/// The tasks that ran against the data of an instance ([`ran_against`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RanAgainst {
    /// They run again, by themselves, once that data is new.
    pub again: Vec<String>,
    /// Those of them that are done, and so do not run again by themselves while that data is not new. One that failed,
    /// or that is stopped at its work, runs again either way.
    pub done: Vec<String>,
}

/// Those of [`needing`] that ran against the data of `name`, or are at work on it, and that something's start runs: a
/// `manual` one runs only when asked for.
pub fn ran_against(
    all: &BTreeMap<String, Node>,
    name: &str,
    records: &BTreeMap<String, TaskRecord>,
    at_work: impl Fn(&str) -> bool,
) -> RanAgainst {
    let mut out = RanAgainst::default();
    for t in needing(all, name) {
        let (working, last) = (at_work(&t), records.get(&t));
        if all.get(&t).is_some_and(|n| n.manual) || !(working || last.is_some()) {
            continue;
        }
        if !working && last.is_some_and(|r| r.result == "done" && r.stale.is_empty()) {
            out.done.push(t.clone());
        }
        out.again.push(t);
    }
    out
}

/// Why a task is asked to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// `doze task <name>`: it runs whatever its state.
    Forced,
    /// Something needs it (a dependant starting, `up`): it runs only if it has to.
    Needed,
}

/// Whether a task has to run, and the words for why (Go's `whyRun`). `needed_by` names the dependant that asked; a
/// `manual` task runs only when forced; `hash` is its inputs' hash now (empty when it lists none).
pub fn why_run(
    ask: Ask,
    manual: bool,
    has_inputs: bool,
    hash: &str,
    last: Option<&TaskRecord>,
    needed_by: Option<&str>,
) -> Option<String> {
    let by = needed_by
        .filter(|b| !b.is_empty())
        .map(|b| format!(" (needed by {b})"))
        .unwrap_or_default();
    if ask == Ask::Forced {
        return Some("asked for".into());
    }
    if manual {
        return None;
    }
    match last {
        None => Some(format!("first run{by}")),
        Some(r) if r.result != "done" => Some(format!("failed last time{by}")),
        Some(r) if !r.stale.is_empty() => Some(format!("{}{by}", r.stale)),
        Some(r) if has_inputs && r.inputs != hash => Some(format!("inputs changed{by}")),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Go's `watchSets`: a watched service also watches the inputs of every task it waits for, through its needs (each
    /// once, depth first); one that did not ask to be watched watches nothing.
    #[test]
    fn a_watched_service_also_watches_the_inputs_of_its_tasks() {
        use crate::process::ProcessSpec;
        use crate::stack::Service;
        let proc = |n: &str| Service::process(n, ProcessSpec::new(["x"], "."));
        let t = |n: &str, g: &str| Service::task(n, TaskSpec::new(["x"], n).inputs(&[g]));
        let stack = crate::stack::Stack {
            name: "t".into(),
            config_name: "doze.hcl".into(),
            data_dir: "/nonexistent".into(),
            state_file: "/nonexistent/s".into(),
            idle_timeout: None,
            extra_env: BTreeMap::new(),
            log_limits: doze_logstore::Options::default(),
            nodes: BTreeMap::new(),
            services: vec![
                proc("app")
                    .watch("src", &["*.rs"])
                    .needs("db")
                    .needs("seed"),
                proc("db").needs("migrate"),
                t("migrate", "*.sql"),
                t("seed", "*.csv").needs("migrate"),
                proc("quiet").needs("migrate"),
            ],
        };
        let sets = |n: &str| -> Vec<(String, Vec<String>)> {
            let svc = stack.service(n).cloned().unwrap_or_else(|| proc("none"));
            watch_sets(&stack, &svc)
                .into_iter()
                .map(|s| (s.dir.to_string_lossy().into_owned(), s.globs))
                .collect()
        };
        let set = |d: &str, g: &str| (d.to_string(), vec![g.to_string()]);
        assert_eq!(
            sets("app"),
            [
                set("src", "*.rs"),
                set("migrate", "*.sql"),
                set("seed", "*.csv")
            ]
        );
        assert!(sets("quiet").is_empty());
    }

    fn rec(result: &str, inputs: &str) -> TaskRecord {
        TaskRecord {
            result: result.into(),
            inputs: inputs.into(),
            ..TaskRecord::default()
        }
    }

    /// Go's `whyRun`, each branch: forced, manual, first run, failed, inputs changed, up to date; "needed by" only
    /// when a dependant asked.
    #[test]
    fn a_task_runs_when_it_has_to_and_says_why() {
        let w = |ask, manual, inputs, hash, last: Option<&TaskRecord>, by| {
            why_run(ask, manual, inputs, hash, last, by)
        };
        let done = rec("done", "h1");
        assert_eq!(
            w(Ask::Forced, true, false, "", Some(&done), None).as_deref(),
            Some("asked for")
        );
        assert_eq!(w(Ask::Needed, true, false, "", None, None), None);
        assert_eq!(
            w(Ask::Needed, false, false, "", None, Some("api")).as_deref(),
            Some("first run (needed by api)")
        );
        assert_eq!(
            w(
                Ask::Needed,
                false,
                false,
                "",
                Some(&rec("failed", "")),
                None
            )
            .as_deref(),
            Some("failed last time")
        );
        assert_eq!(
            w(Ask::Needed, false, true, "h2", Some(&done), Some("")).as_deref(),
            Some("inputs changed")
        );
        assert_eq!(w(Ask::Needed, false, true, "h1", Some(&done), None), None);
        assert_eq!(
            w(Ask::Needed, false, false, "h2", Some(&done), None),
            None,
            "no inputs: the hash is not looked at"
        );
    }
}
