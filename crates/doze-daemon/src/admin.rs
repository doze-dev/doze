//! `reset`, `resources` and `admin` (Go's `handler.Reset`, `Resources`, `Admin` and `runtime.ResetData`): an
//! instance's data wiped, and a module instance's resources and data actions, asked of its module. Nothing here names a
//! module: whatever a module offers comes from its manifest.

use crate::Daemon;
use doze_control::{ActionView, ResourceView, Response, fault};
use doze_engine::modules::ModuleInstance;
use std::sync::Arc;

fn failed(error: String, code: &str) -> Response {
    Response {
        ok: false,
        error,
        code: code.into(),
        ..Response::default()
    }
}

fn ok() -> Response {
    Response {
        ok: true,
        ..Response::default()
    }
}

fn declared(d: &Daemon, name: &str) -> bool {
    d.engine().get(name).is_some()
}

fn not_declared(name: &str) -> Response {
    failed(
        format!("instance {name:?} is not declared"),
        fault::NOT_FOUND,
    )
}

/// What a job run by [`while_kept_off`] made, and how putting the instance back into the run went.
pub(crate) struct KeptOff<T> {
    pub(crate) made: T,
    pub(crate) put_back: Result<(), String>,
}

/// Runs `work` on `name` (`doing` says what it is, as in "is being reset") while nothing can start it: holds the
/// name (one reset, migrate, add or remove at a time), turns the instance off, which stops it and refuses every wake,
/// and when `work` ends puts it back as it was. A stop alone is not enough for work on an instance's data: stopping
/// a database drops its clients, a pooled client reconnects within milliseconds, and that connection would start
/// the engine on the folder being worked on.
///
/// The work owns the hold, not the request: it runs as a task of its own, so when the caller gives up half-way (its
/// client hung up and the request was dropped) the work goes on to its end with the instance still off and the
/// name still held, and only then puts the instance back. A folder half deleted is never started on.
pub(crate) async fn while_kept_off<T, F>(
    d: &Daemon,
    name: &str,
    doing: &'static str,
    work: impl FnOnce() -> F + Send + 'static,
) -> Result<KeptOff<T>, String>
where
    F: std::future::Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let held = d.claim(name, doing)?;
    let (e, owned) = (d.engine().clone(), name.to_owned());
    let job = tokio::spawn(async move {
        let (_held, name) = (held, owned);
        let was_off = e.get(&name).is_some_and(|i| i.off);
        // For a task that ends without reaching its last lines (its work panicked).
        let mut back = PutBack {
            engine: e.clone(),
            name: name.clone(),
            owed: !was_off,
        };
        e.set_off(&name, true)
            .await
            .map_err(|err| format!("stopping {name:?}: {err}"))?;
        let made = work().await;
        let put_back = match was_off {
            true => Ok(()),
            false => e.set_off(&name, false).await.map_err(|err| {
                format!(
                    "{name:?} is still turned off, and putting it back into the run failed: {err}"
                )
            }),
        };
        back.owed = false;
        Ok(KeptOff { made, put_back })
    });
    job.await
        .map_err(|err| format!("the work on {name:?} ended before it was done: {err}"))?
}

/// Puts an instance that [`while_kept_off`] turned off back into the run when its task ends without doing so.
struct PutBack {
    engine: doze_engine::Engine,
    name: String,
    /// The instance was on before and has not been put back yet.
    owed: bool,
}

impl Drop for PutBack {
    fn drop(&mut self) {
        if !self.owed {
            return;
        }
        let (engine, name) = (self.engine.clone(), std::mem::take(&mut self.name));
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                let _ = engine.set_off(&name, false).await;
            });
        }
    }
}

/// `reset`: stops the instance and keeps it from waking, removes its data and run folders, and forgets a task's
/// last run (it runs again at its next trigger). The instance is back in the run, asleep, when this answers.
pub(crate) async fn reset(d: &Daemon, name: &str) -> Response {
    if name.is_empty() {
        return failed("reset needs an instance name".into(), "");
    }
    if !declared(d, name) {
        return not_declared(name);
    }
    let (owned, its) = (d.clone(), name.to_owned());
    let wiped = while_kept_off(d, name, "reset", move || async move {
        // Its containers go with its data (`crate::container::for_modules`).
        crate::container::for_modules::remove_owned_by(owned.module(&its)).await;
        // A data folder can hold many files, and the task record is a file rewritten: on a blocking thread.
        let d = owned.clone();
        owned
            .heavy(move || wipe(&d, &its))
            .await
            .unwrap_or_else(|err| failed(err, ""))
    })
    .await;
    match wiped {
        Err(err) => failed(err, ""),
        Ok(KeptOff { made, put_back }) if made.ok => match put_back {
            Ok(()) => made,
            Err(err) => failed(format!("the data of {name:?} was removed, but {err}"), ""),
        },
        Ok(KeptOff { made, .. }) => made,
    }
}

/// The note a module leaves beside an instance's data folder while a `migrate` of it is under way
/// (`<data folder>.migrating`, a plain file). It refuses every start until the move is mended. A reset starts over,
/// so the note goes with the data: nobody is left to remove a file by hand before an empty instance starts.
fn migrating_note(data: &std::path::Path) -> Option<std::path::PathBuf> {
    let name = data.file_name()?.to_string_lossy().into_owned();
    Some(data.with_file_name(format!("{name}.migrating")))
}

/// Removes `name`'s data and run folders, then the note of an unfinished migrate, and forgets a task's last run.
/// It blocks.
fn wipe(d: &Daemon, name: &str) -> Response {
    let e = d.engine();
    let stack = e.stack();
    for (what, dir) in [
        ("data", stack.cluster_dir(name)),
        ("sockets", stack.run_dir().join(name)),
    ] {
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return failed(format!("removing {what} for {name:?}: {err}"), ""),
        }
    }
    // After the data: a reset cut short between the two leaves the note to refuse a start, never a start on what
    // is left of the data.
    if let Some(note) = migrating_note(&stack.cluster_dir(name)).filter(|n| n.is_file()) {
        match std::fs::remove_file(&note) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return failed(
                    format!("removing {} for {name:?}: {err}", note.display()),
                    "",
                );
            }
        }
    }
    if e.is_task(name) {
        e.set_task_record(name, None);
    }
    ok()
}

/// The module instance `name` and whether it runs; `Err` is the answer to give.
fn module(d: &Daemon, name: &str) -> Result<Option<Arc<ModuleInstance>>, Box<Response>> {
    if !declared(d, name) {
        return Err(Box::new(not_declared(name)));
    }
    Ok(d.module(name))
}

fn running(d: &Daemon, name: &str) -> bool {
    d.engine().get(name).is_some_and(|i| i.state.running())
}

fn not_running(name: &str) -> Response {
    failed(
        format!("instance {name:?} is not running — boot it first"),
        "",
    )
}

/// Its module's data actions, as the wire shows them.
pub(crate) fn action_views(m: &doze_module_proto::msg::hello::Manifest) -> Vec<ActionView> {
    m.actions
        .iter()
        .map(|a| ActionView {
            id: a.id.clone(),
            label: a.label.clone(),
            kind: a.kind.clone(),
            destructive: a.destructive,
            input_hint: a.input_hint.clone().unwrap_or_default(),
            fields: a.fields.iter().map(field_view).collect(),
        })
        .collect()
}

fn field_view(f: &doze_module_proto::msg::blocks::Field) -> doze_control::FieldView {
    doze_control::FieldView {
        id: f.id.clone(),
        label: f.label.clone(),
        kind: f.kind.clone(),
        required: f.required,
        default: f.default.clone().unwrap_or_default(),
        choices: f.choices.clone(),
        min: f.min,
        max: f.max,
        help: f.help.clone().unwrap_or_default(),
    }
}

/// Go's `Resources`: a module instance's resources with a status line, and its module's data actions. Empty for an
/// instance whose module offers none (or that is not a module's); an error when it does not run.
pub(crate) async fn resources(d: &Daemon, name: &str) -> Response {
    let mi = match module(d, name) {
        Ok(Some(mi)) => mi,
        Ok(None) => return ok(),
        Err(r) => return *r,
    };
    match mi.has_admin().await {
        Ok(true) => {}
        Ok(false) => return ok(),
        Err(err) => return failed(err, ""),
    }
    if !running(d, name) {
        return not_running(name);
    }
    let ctx = d.engine().ctx_for(name);
    let res = match mi.resources(&ctx).await {
        Ok(r) => r,
        Err(err) => return failed(err, ""),
    };
    let actions = mi
        .manifest()
        .await
        .map(|m| action_views(&m))
        .unwrap_or_default();
    Response {
        ok: true,
        resources: res
            .into_iter()
            .map(|r| ResourceView {
                kind: r.kind,
                name: r.name,
                status: r.status,
                info: r.info,
            })
            .collect(),
        actions,
        ..Response::default()
    }
}

/// Go's `Admin`: runs data action `action` on `resource` of a running module instance; what the module says it did.
pub(crate) async fn admin(d: &Daemon, req: &doze_control::Request) -> Response {
    let name = req.db.as_str();
    let mi = match module(d, name) {
        Ok(mi) => mi,
        Err(r) => return *r,
    };
    let has = match &mi {
        Some(mi) => mi.has_admin().await.unwrap_or(false),
        None => false,
    };
    let Some(mi) = mi.filter(|_| has) else {
        let engine = d.label(name).map(|l| l.engine).unwrap_or_default();
        return failed(
            format!("instance {name:?} ({engine}) has no data actions"),
            "",
        );
    };
    if !running(d, name) {
        return not_running(name);
    }
    let ctx = d.engine().ctx_for(name);
    let input = (!req.input.is_empty()).then(|| req.input.clone());
    // A client that sends values knows forms, whether or not it says so.
    let form = (req.form || !req.values.is_empty()).then(|| req.values.clone());
    match mi
        .run_action(&ctx, &req.action, &req.resource, input, form)
        .await
    {
        Ok(result) => Response {
            ok: true,
            result,
            ..Response::default()
        },
        Err(err) => Response {
            // Only a refusal of a form field names one (never a problem in the instance's configuration).
            field: err.field.clone().unwrap_or_default(),
            ..failed(err.describe(), "")
        },
    }
}

/// `migrate` (additive; Go's CLI did postgres's own dump and restore): the instance's module moves its data to the
/// version its block declares. It is stopped and kept from waking while its module works; nothing here knows what
/// the module does.
pub(crate) async fn migrate(d: &Daemon, name: &str) -> Response {
    if name.is_empty() {
        return failed("migrate needs an instance name".into(), "");
    }
    let engine = d.label(name).map(|l| l.engine).unwrap_or_default();
    let none = || {
        failed(
            format!(
                "{name} is {engine}; its module has no migration (it keeps its data across versions, or has no such step)"
            ),
            "",
        )
    };
    let mi = match module(d, name) {
        Ok(Some(mi)) => mi,
        Ok(None) => return none(),
        Err(r) => return *r,
    };
    match mi.has_migrate().await {
        Ok(true) => {}
        Ok(false) => return none(),
        Err(err) => return failed(err, ""),
    }
    let ctx = d.engine().ctx_for(name);
    let KeptOff {
        made: moved,
        put_back,
    } = match while_kept_off(d, name, "migrated", move || async move {
        mi.migrate(&ctx).await
    })
    .await
    {
        Ok(kept) => kept,
        Err(err) => return failed(err, ""),
    };
    if let Err(err) = put_back {
        return match moved {
            Ok(said) => failed(format!("the migration ran ({said}), but {err}"), ""),
            Err(why) => failed(format!("{why}; and {err}"), ""),
        };
    }
    match moved {
        Ok(said) => Response {
            ok: true,
            result: said,
            ..Response::default()
        },
        Err(err) => failed(err, ""),
    }
}

#[cfg(all(test, unix))]
#[path = "admin_tests.rs"]
mod tests;
