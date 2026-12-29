//! Rule 6, one model and three renderings: each command builds a typed result once, and it is drawn for a terminal
//! (colour), for a pipe (the same words without it) and as JSON (the envelope's `data`). Plain and JSON are the stable
//! contracts the transcript tests pin. `data` is each result serialised in its own field order, as Go's structs are.

use crate::cmd::{
    backup, bug, docs, doctor, down, format, init, lint, logs, modules, report, restore, settings,
    setup, status, task, update, upgrade, verify, version, why,
};
use crate::paint::Paint;
use crate::plan::Plan;
use serde::{Serialize, Serializer};

/// A command's result.
#[derive(Debug)]
pub enum View {
    /// Printed as it is (a completion script).
    Raw(String),
    /// Nothing to print (the background refresh).
    Silent,
    /// Already written as it happened (`logs -f`, `status -w`): nothing more, and no envelope after NDJSON.
    Streamed,
    /// Printed in full, errors included, by a command that is a library of its own (`doze containers …`): nothing
    /// more is written, and this is the process exit code.
    Exited(u8),
    /// The address of a page that was opened in the browser; with `--json` nothing opens it.
    Web(String),
    Version(version::Info),
    Settings(settings::Listing),
    Plan(Plan),
    Docs(Box<docs::Page>),
    Modules(modules::Listing),
    Verify(verify::Report),
    Doctor(doctor::Report),
    /// The script a privileged command would run (`--dry-run`).
    Script(setup::Script),
    /// What a privileged command did, and each part as it stands after.
    Ran(setup::Ran),
    Status(Box<status::Report>),
    Graph(Box<status::Report>),
    /// What a verb did; each line was printed as it happened, so nothing is drawn after.
    Verbs(report::Report),
    Tasks(task::Listing),
    Backup(backup::Copied),
    Backups(backup::Listing),
    Restored(restore::Restored),
    Logs(logs::Report),
    Why(Box<why::Why>),
    Lint(lint::Verdict),
    Fmt(format::Formatted),
    Inited(init::Inited),
    Upgraded(upgrade::Upgraded),
    Bug(bug::Report),
    Updated(update::Updated),
    Uninstalled(Box<crate::cmd::uninstall::Report>),
    Stopped(down::Stopped),
    /// A module's web console, opened or (with no display) its address.
    Console(crate::cmd::console::Console),
    Env(crate::cmd::env::Vars),
    Url(crate::cmd::env::Line),
    Outputs(crate::cmd::outputs::Listing),
}

impl View {
    /// For a person: `p` says whether stdout takes colour.
    pub(crate) fn human(&self, p: Paint) -> String {
        match self {
            View::Raw(s) => s.clone(),
            View::Silent | View::Streamed | View::Exited(_) | View::Verbs(_) => String::new(),
            View::Web(url) => format!("→ opened {url} in your browser\n"),
            View::Console(c) => c.human(),
            View::Env(e) => e.human(p),
            View::Url(u) => format!("{}\n", u.url),
            View::Outputs(o) => o.human(p),
            View::Version(v) => v.human(),
            View::Settings(l) => l.human(p),
            View::Plan(plan) => plan.render(p),
            View::Docs(page) => page.human(p),
            View::Modules(l) => l.human(p),
            View::Verify(r) => r.human(p),
            View::Doctor(r) => r.human(p),
            View::Script(s) => s.human(),
            View::Ran(r) => r.human(p),
            View::Status(r) => r.human(p),
            View::Graph(r) => r.graph(p),
            View::Tasks(t) => t.human(p),
            View::Backup(b) => b.human(p),
            View::Backups(l) => l.human(p),
            View::Restored(r) => r.human(p),
            View::Logs(l) => l.human(p),
            View::Why(w) => w.human(p),
            View::Lint(v) => v.human(p),
            View::Fmt(f) => f.human(p),
            View::Inited(i) => i.human(p),
            View::Upgraded(u) => u.human(p),
            View::Bug(b) => b.human(p),
            View::Updated(u) => u.human(p),
            View::Uninstalled(u) => u.human(p),
            View::Stopped(d) => d.human(p),
        }
    }

    /// Whether the envelope carries no `data` for it.
    pub(crate) fn is_empty(&self) -> bool {
        matches!(
            self,
            View::Raw(_) | View::Silent | View::Streamed | View::Exited(_)
        )
    }
}

#[derive(Serialize)]
struct Web<'a> {
    /// The address, by the name it had when a browser was opened too.
    opened: &'a str,
    in_browser: bool,
}

#[derive(Serialize)]
struct DryRun<'a> {
    dry_run: bool,
    applies_with: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    refused: &'a str,
    plan: &'a [crate::plan::Group],
}

impl Serialize for View {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            View::Raw(_) | View::Silent | View::Streamed | View::Exited(_) => s.serialize_none(),
            View::Web(url) => Web {
                opened: url,
                in_browser: false,
            }
            .serialize(s),
            View::Console(c) => c.serialize(s),
            View::Env(e) => e.serialize(s),
            View::Url(u) => u.serialize(s),
            View::Outputs(o) => o.serialize(s),
            View::Version(v) => v.serialize(s),
            View::Settings(l) => l.serialize(s),
            View::Plan(plan) => DryRun {
                dry_run: true,
                applies_with: &plan.applies_with,
                refused: &plan.refused,
                plan: &plan.groups,
            }
            .serialize(s),
            View::Docs(page) => page.serialize(s),
            View::Modules(l) => l.serialize(s),
            View::Verify(r) => r.serialize(s),
            View::Doctor(r) => r.serialize(s),
            View::Script(x) => x.serialize(s),
            View::Ran(r) => r.serialize(s),
            View::Status(r) | View::Graph(r) => r.json().serialize(s),
            View::Verbs(r) => r.serialize(s),
            View::Tasks(t) => t.serialize(s),
            View::Backup(b) => b.serialize(s),
            View::Backups(l) => l.serialize(s),
            View::Restored(r) => r.serialize(s),
            View::Logs(l) => l.serialize(s),
            View::Why(w) => w.serialize(s),
            View::Lint(v) => v.serialize(s),
            View::Fmt(f) => f.serialize(s),
            View::Inited(i) => i.serialize(s),
            View::Upgraded(u) => u.serialize(s),
            View::Bug(b) => b.serialize(s),
            View::Updated(u) => u.serialize(s),
            View::Stopped(d) => d.serialize(s),
            View::Uninstalled(u) => u.serialize(s),
        }
    }
}
