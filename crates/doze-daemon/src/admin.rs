//! `reset`, `resources` and `admin` (Go's `handler.Reset`, `Resources`, `Admin` and `runtime.ResetData`): an
//! instance's data wiped, and a module instance's resources and data actions, asked of its module. Nothing here names a
//! module: whatever a module offers comes from its manifest.

use crate::Daemon;
use crate::container::ContainerPlanner;
use crate::container::reset::{Found, NotReset, Owed, was_container};
use doze_control::{ActionView, ResetView, ResourceView, Response, fault};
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

/// Whether [`while_kept_off`] puts the instance back when its work ends.
pub(crate) struct OffRule<T> {
    /// It was off before, and is left so: [`off_now`], or what a note of earlier work says.
    pub(crate) was_off: fn(&doze_engine::Engine, &str) -> bool,
    /// Of what the work made, whether it may go back.
    pub(crate) back: fn(&T) -> bool,
}

/// Runs `work` on `name` (`doing` says what it is, as in "is being reset") while nothing can start it: holds the
/// name (one reset, migrate, add or remove at a time), turns the instance off, which stops it and refuses every wake,
/// and when `work` ends puts it back as it was. A stop alone is not enough for work on an instance's data: stopping
/// a database drops its clients, a pooled client reconnects within milliseconds, and that connection would start
/// the engine on the folder being worked on.
///
/// The work owns the hold, not the request: it runs as a task of its own, so when the caller gives up half-way (its
/// client hung up and the request was dropped) the work goes on to its end with the instance still off and the
/// name still held, and only then puts the instance back. A folder half deleted is never started on: `rule` says
/// whether the instance may go back into the run at all. The work is told whether it was off before. `first` runs once the
/// name is held and before the instance is stopped, for what has to end while it still answers.
pub(crate) async fn while_kept_off<T, F>(
    d: &Daemon,
    name: &str,
    doing: &'static str,
    rule: OffRule<T>,
    first: impl Future<Output = ()> + Send + 'static,
    work: impl FnOnce(bool) -> F + Send + 'static,
) -> Result<KeptOff<T>, String>
where
    F: std::future::Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let held = d.claim(name, doing)?;
    let (e, owned) = (d.engine().clone(), name.to_owned());
    let job = tokio::spawn(async move {
        let (_held, name) = (held, owned);
        let was_off = (rule.was_off)(&e, &name);
        // For a task that ends without reaching its last lines (its work panicked).
        let mut guard = PutBack {
            engine: e.clone(),
            name: name.clone(),
            owed: !was_off,
        };
        first.await;
        e.set_off(&name, true)
            .await
            .map_err(|err| format!("stopping {name:?}: {err}"))?;
        let made = work(was_off).await;
        let put_back = match was_off || !(rule.back)(&made) {
            true => Ok(()),
            false => e.set_off(&name, false).await.map_err(|err| {
                format!(
                    "{name:?} is still turned off, and putting it back into the run failed: {err}"
                )
            }),
        };
        guard.owed = false;
        Ok(KeptOff { made, put_back })
    });
    job.await
        .map_err(|err| format!("the work on {name:?} ended before it was done: {err}"))?
}

/// `name` is turned off.
fn off_now(e: &doze_engine::Engine, name: &str) -> bool {
    e.get(name).is_some_and(|i| i.off)
}

/// `name` was turned off before its reset: a reset that failed left it off, and its note says how it was before that.
fn off_before(e: &doze_engine::Engine, name: &str) -> bool {
    match owed_of(&resetting_note(&e.stack().cluster_dir(name))) {
        Some(owed) if !owed.folder_done => owed.off,
        _ => off_now(e, name),
    }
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
/// last run (it runs again at its next trigger). The instance is back in the run, asleep, when this answers. When
/// the removal fails part-way it is not: it stays turned off, so nothing starts on what is left of the data. `agreed`:
/// the names a person said yes to; of a container nothing else is deleted.
pub(crate) async fn reset(d: &Daemon, name: &str, agreed: Option<Vec<String>>) -> Response {
    if name.is_empty() {
        return failed("reset needs an instance name".into(), "");
    }
    if !declared(d, name) {
        return not_declared(name);
    }
    let block = d.container(name);
    if let (Some(block), Some(names)) = (&block, &agreed) {
        block.agreed_to(names);
    }
    // Asked before it is stopped: one that cannot be reset is left running.
    let mut plan = crate::reset_plan::of(d, name).await;
    if let Some(why) = crate::reset_plan::not_agreed(&plan.deletes, agreed.as_deref()) {
        plan.refused = why;
    }
    if !plan.refused.is_empty() && !resetting_note(&d.engine().stack().cluster_dir(name)).is_file()
    {
        return failed(nothing_removed(name, &plan.refused), "");
    }
    let (owned, its) = (d.clone(), name.to_owned());
    let its_tasks = {
        let (e, name, any) = (d.engine().clone(), name.to_owned(), block.is_some());
        async move {
            if any {
                stop_its_tasks(&e, &name).await;
            }
        }
    };
    let rule = OffRule {
        was_off: off_before,
        back: whole,
    };
    let work = move |was_off| async move {
        // Its containers go with its data (`crate::container::for_modules`).
        crate::container::for_modules::remove_owned_by(owned.module(&its)).await;
        // A data folder can hold many files, and the task record is a file rewritten: on a blocking thread.
        let e = owned.engine().clone();
        let wiped = owned
            .heavy(move || wipe(&e, &its, block.as_deref(), agreed.as_deref(), was_off))
            .await;
        wiped.map_err(NotReset::midway).and_then(|w| w)
    };
    match while_kept_off(d, name, "reset", rule, its_tasks, work).await {
        Err(err) => failed(err, ""),
        Ok(KeptOff {
            made: Ok(did),
            put_back,
            ..
        }) => match put_back {
            Ok(()) => Response { reset: did, ..ok() },
            Err(err) => failed(format!("the data of {name:?} was removed, but {err}"), ""),
        },
        Ok(KeptOff { made: Err(not), .. }) => {
            let said = if not.begun {
                not_reset(name, &not.why)
            } else {
                nothing_removed(name, &not.why)
            };
            failed(said, "")
        }
    }
}

/// Nothing is half deleted: the reset finished, or never began.
fn whole(made: &Result<Option<ResetView>, NotReset>) -> bool {
    made.as_ref().err().is_none_or(|not| !not.begun)
}

/// What to say of a reset that could not begin: the instance and its data are as they were.
fn nothing_removed(name: &str, why: &str) -> String {
    format!("nothing of {name} was removed: {why}")
}

/// A task at work against `name` is stopped: it would end `done` for work it did, in part, on data that is deleted.
/// Each is asked, whatever its state says (one is `booting` for as long as its command runs), and one with nothing under
/// way is left as it is. A stopped one has failed, and runs again at its next trigger. One started again before `name`
/// is off is caught by `data_is_new`.
async fn stop_its_tasks(e: &doze_engine::Engine, name: &str) {
    for task in e.tasks_needing(name) {
        if let Err(err) = e.stop(&task, doze_engine::Cause::Command).await {
            crate::say::say(format_args!(
                "stopping {task} for the reset of {name}: {err}"
            ));
        }
    }
}

/// What to say of a reset that did not remove everything: what is left, that nothing starts on it, and the way on.
pub(crate) fn not_reset(name: &str, why: &str) -> String {
    format!(
        "{why}. {name:?} stays turned off so that nothing starts on what is left of its data: run `doze reset {name}` again, which puts it back as it was"
    )
}

/// The note a reset leaves beside an instance's data folder (`<data folder>.resetting`) from before it removes
/// anything until everything is removed: an empty file, or for a container what it owes ([`Owed`]). A daemon stopped
/// in the middle of a reset leaves it, and the next daemon finishes the reset before anything can start
/// (`crate::resets_owed`): the user asked for an empty instance, and data half removed is not data to start on.
pub(crate) fn resetting_note(data: &std::path::Path) -> std::path::PathBuf {
    let mut note = data.as_os_str().to_owned();
    note.push(".resetting");
    note.into()
}

/// What the note says an earlier reset still has to delete; `None`: no reset is under way.
pub(crate) fn owed_of(note: &std::path::Path) -> Option<Owed> {
    match std::fs::read_to_string(note) {
        Ok(text) => Some(Owed::read(&text)),
        Err(_) => note.is_file().then(Owed::default),
    }
}

/// Writes the note whole or not at all (a file beside it, renamed over it): one that is there already names what was
/// deleted before, and must not be lost to a crash here.
pub(crate) fn write_note(note: &std::path::Path, owed: &Owed) -> Result<(), String> {
    let write = || {
        if let Some(dir) = note.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut new = note.as_os_str().to_owned();
        new.push(".new");
        let mut f = std::fs::File::create(&new)?;
        std::io::Write::write_all(&mut f, owed.text().as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&new, note)
    };
    write().map_err(|err: std::io::Error| {
        format!("{} could not be written first ({err})", note.display())
    })
}

/// Waits, for at most `bound`, until no instance is being reset, migrated, added or removed, and says what it waits
/// for. A daemon asked to stop calls it before it stops anything: work on an instance's data is not cut off in the
/// middle when a moment more would let it end.
pub(crate) async fn let_work_end(
    d: &Daemon,
    bound: std::time::Duration,
    say: &mut (dyn FnMut(String) + Send),
) {
    const LOOK: std::time::Duration = std::time::Duration::from_millis(50);
    let under_way = || {
        crate::lock(&d.inner.busy)
            .iter()
            .map(|(name, doing)| format!("{name:?} is being {doing}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let first = under_way();
    if first.is_empty() {
        return;
    }
    say(format!(
        "waiting up to {}s before stopping: {first}",
        bound.as_secs()
    ));
    let from = tokio::time::Instant::now();
    while from.elapsed() < bound {
        tokio::time::sleep(LOOK).await;
        if under_way().is_empty() {
            return;
        }
    }
    say(format!(
        "stopping all the same: {}; the next start finishes a reset, and says how to mend a migration",
        under_way()
    ));
}

/// The note a module leaves beside an instance's data folder while a `migrate` of it is under way
/// (`<data folder>.migrating`, a plain file). It refuses every start until the move is mended. A reset starts over,
/// so the note goes with the data: nobody is left to remove a file by hand before an empty instance starts.
fn migrating_note(data: &std::path::Path) -> Option<std::path::PathBuf> {
    let name = data.file_name()?.to_string_lossy().into_owned();
    Some(data.with_file_name(format!("{name}.migrating")))
}

/// Removes `name`'s container and its volumes (`container`, when it is a container block), its data and run folders and
/// the note of an unfinished migrate, and has the tasks that need new data run again, all between writing and removing
/// the note that a reset is under way. Answers what it did to a container. `agreed`: nothing else of a container's is
/// deleted. `was_off`: how it was before, kept in the note for a reset that takes this one up. It blocks.
pub(crate) fn wipe(
    e: &doze_engine::Engine,
    name: &str,
    container: Option<&ContainerPlanner>,
    agreed: Option<&[String]>,
    was_off: bool,
) -> Result<Option<ResetView>, NotReset> {
    let data = e.stack().cluster_dir(name);
    let note = resetting_note(&data);
    let earlier = owed_of(&note);
    let owed = Owed {
        off: was_off,
        ..earlier.clone().unwrap_or_default()
    };
    // One an earlier reset left half done is still that, however early this one ends.
    let begun = |not: NotReset| NotReset {
        begun: not.begun || earlier.as_ref().is_some_and(|o| !o.folder_done),
        ..not
    };
    // What its container's reset owes, when it was one and is something else now.
    let of_container = container.is_none() && !owed.volumes.is_empty();
    let folder = (container.is_some() || of_container)
        .then(|| crate::reset_plan::folder_held(&data))
        .flatten();
    // The last look before anything goes: what it found is what is deleted.
    let mut begin = |found: &Found| {
        crate::reset_plan::Tasks::of(e, name)?;
        let deletes: Vec<_> = found.deletes.iter().chain(&folder).cloned().collect();
        match crate::reset_plan::not_agreed(&deletes, agreed) {
            Some(why) => Err(why),
            None => write_note(&note, &found.owed),
        }
    };
    let mut did = match container {
        None if of_container => {
            let readable = crate::reset_plan::Tasks::of(e, name);
            readable
                .and_then(|_| write_note(&note, &owed))
                .map_err(|why| begun(NotReset::before(why)))?;
            Some(was_container(&owed, folder))
        }
        None => {
            write_note(&note, &owed).map_err(|why| begun(NotReset::before(why)))?;
            None
        }
        Some(p) => {
            let mut plan = crate::reset_plan::view(p.reset(&owed, &mut begin).map_err(begun)?);
            plan.deletes.extend(folder);
            Some(plan)
        }
    };
    remove_folders(&e.stack(), name).map_err(NotReset::midway)?;
    if let Some(plan) = did.as_mut() {
        settle_tasks(e, name, plan)?;
    }
    if e.is_task(name) {
        e.set_task_record(name, None);
    }
    close_note(&note, of_container.then_some(&owed))
        .map_err(|err| {
            NotReset::midway(format!(
                "the data of {name:?} is removed, but not the note that a reset is under way: {err}"
            ))
        })
        .map(|()| did)
}

/// Last: with the note gone the reset is done, and the instance starts empty. One that `owes` its container's volumes
/// still keeps it, for them alone.
fn close_note(note: &std::path::Path, owes: Option<&Owed>) -> Result<(), String> {
    if let Some(owed) = owes {
        let only = Owed {
            off: false,
            folder_done: true,
            ..owed.clone()
        };
        return write_note(note, &only);
    }
    match std::fs::remove_file(note) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.to_string()),
        _ => Ok(()),
    }
}

/// Has the tasks that ran against the data of `name` run again, when it starts empty, and says in `plan` which. When it
/// does not, what they did may still be there, and none is touched.
fn settle_tasks(e: &doze_engine::Engine, name: &str, plan: &mut ResetView) -> Result<(), NotReset> {
    crate::reset_plan::Tasks::of(e, name)
        .map_err(NotReset::midway)?
        .put(plan);
    if plan.empty {
        e.data_is_new(name).map_err(|err| {
            NotReset::midway(format!(
                "the data of {name:?} is removed, but the tasks that ran against it could not be told to run again: {err}"
            ))
        })?;
    }
    Ok(())
}

/// Removes `name`'s data and run folders, then the note of an unfinished migrate.
fn remove_folders(stack: &doze_engine::Stack, name: &str) -> Result<(), String> {
    for (what, dir) in [
        ("data", stack.cluster_dir(name)),
        ("sockets", stack.run_dir().join(name)),
    ] {
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(format!(
                    "removing {what} for {name:?}: {err}; part of {} is left",
                    dir.display()
                ));
            }
        }
    }
    // After the data: a reset cut short between the two leaves the note to refuse a start, never a start on what
    // is left of the data.
    if let Some(note) = migrating_note(&stack.cluster_dir(name)).filter(|n| n.is_file()) {
        match std::fs::remove_file(&note) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(format!("removing {} for {name:?}: {err}", note.display())),
        }
    }
    Ok(())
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
        ..
    } = match while_kept_off(
        d,
        name,
        "migrated",
        OffRule {
            was_off: off_now,
            // A migrate that failed leaves its own note, which refuses the start and says how to mend it.
            back: |_| true,
        },
        async {},
        move |_| async move { mi.migrate(&ctx).await },
    )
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
