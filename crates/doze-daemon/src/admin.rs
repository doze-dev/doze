//! `reset`, `resources` and `admin` (Go's `handler.Reset`, `Resources`, `Admin` and `runtime.ResetData`): an
//! instance's data wiped, and a module instance's resources and data actions, asked of its module. Nothing here names a
//! module: whatever a module offers comes from its manifest.

use crate::Daemon;
use crate::container::ContainerPlanner;
use crate::container::reset::{Found, NotReset, was_container};
use crate::reset_note::{self, Owed};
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
    /// It was off before, and is left so: [`off_now`], or [`off_before`] a reset.
    pub(crate) was_off: fn(&Daemon, &str) -> bool,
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
    let (d, owned) = (d.clone(), name.to_owned());
    let job = tokio::spawn(async move {
        let (_held, name) = (held, owned);
        let e = d.engine().clone();
        let was_off = (rule.was_off)(&d, &name);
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
fn off_now(d: &Daemon, name: &str) -> bool {
    d.engine().get(name).is_some_and(|i| i.off)
}

/// `name` was turned off before its reset. One that a reset left off, for it failed, was as that reset found it; one that
/// this daemon could not finish at its start was on, for off is of one run of a daemon.
fn off_before(d: &Daemon, name: &str) -> bool {
    let owed = || {
        let owed = reset_note::read(&reset_note::of(d.engine(), name));
        owed.is_some_and(|o| o.in_the_way(d.container(name).is_some()))
    };
    let before = crate::lock(&d.inner.before_reset).get(name).copied();
    off_now(d, name) && before.unwrap_or_else(|| !owed())
}

/// Keeps how `name` was while a reset of it is half done (`made`), for the one that finishes it.
fn keep_before(d: &Daemon, name: &str, was_off: bool, made: &Result<Option<ResetView>, NotReset>) {
    let mut all = crate::lock(&d.inner.before_reset);
    if whole(made) {
        all.remove(name);
    } else {
        all.insert(name.to_owned(), was_off);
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
    let agreed = match (&block, agreed) {
        (Some(_), None) => return failed(nothing_removed(name, NO_LIST), ""),
        (_, agreed) => agreed.unwrap_or_default(),
    };
    if let Some(block) = &block {
        block.agreed_to(&agreed);
        // Asked before it is stopped: one that cannot be reset is left running.
        let plan = crate::reset_plan::of(d, name).await;
        let more = crate::reset_plan::not_agreed(&plan.view.deletes, &agreed, &plan.fresh);
        let refused = more.unwrap_or(plan.view.refused);
        if !refused.is_empty() && !reset_note::of(d.engine(), name).is_file() {
            return failed(nothing_removed(name, &refused), "");
        }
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
        let (e, name) = (owned.engine().clone(), its.clone());
        let wiped = owned
            .heavy(move || wipe(&e, &name, block.as_deref(), &agreed))
            .await;
        let made = wiped.map_err(NotReset::midway).and_then(|w| w);
        keep_before(&owned, &its, was_off, &made);
        made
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

/// What to say to a client whose reset of a container names nothing: one from before the names were asked for shows a
/// person no list, and what goes may be more than they think.
const NO_LIST: &str = "the doze that asked did not say which of its container and volumes may go, as an older doze does not: update doze (the command line and the app), and ask again";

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
/// the note that a reset is under way (`crate::reset_note`). Answers what it did to a container. `agreed`: nothing else
/// of a container's is deleted. It blocks.
pub(crate) fn wipe(
    e: &doze_engine::Engine,
    name: &str,
    container: Option<&ContainerPlanner>,
    agreed: &[String],
) -> Result<Option<ResetView>, NotReset> {
    let data = e.stack().cluster_dir(name);
    let note = reset_note::of(e, name);
    let earlier = reset_note::read(&note);
    // One an earlier reset left half done is still that, however early this one ends.
    let half = |o: &Owed| o.in_the_way(container.is_some());
    let begun = |not: NotReset| NotReset {
        begun: not.begun || earlier.as_ref().is_some_and(half),
        ..not
    };
    // The folder is owed from here, whatever an earlier note says of it: it has filled since.
    let owed = Owed {
        folder: true,
        ..earlier.clone().unwrap_or_default()
    };
    // What its container's reset owes, when it was one and is something else now.
    let waits = (container.is_none() && owed.of_container()).then_some(&owed);
    let folder = (container.is_some() || waits.is_some())
        .then(|| crate::reset_plan::folder_held(&data))
        .flatten();
    // The last look before anything goes: what it found is what is deleted.
    let mut begin = |found: &Found| {
        crate::reset_plan::Tasks::of(e, name)?;
        let deletes: Vec<_> = found.deletes.iter().chain(&folder).cloned().collect();
        match crate::reset_plan::not_agreed(&deletes, agreed, &found.fresh) {
            Some(why) => Err(why),
            None => reset_note::write(&note, &found.owed),
        }
    };
    let mut did = match container {
        Some(p) => {
            let mut plan = crate::reset_plan::view(p.reset(&owed, &mut begin).map_err(begun)?);
            plan.deletes.extend(folder);
            Some(plan)
        }
        None => {
            let readable = match waits {
                Some(_) => crate::reset_plan::Tasks::of(e, name).map(|_| ()),
                None => Ok(()),
            };
            readable
                .and_then(|()| reset_note::write(&note, &owed))
                .map_err(|why| begun(NotReset::before(why)))?;
            waits.map(|owed| was_container(owed, folder))
        }
    };
    remove_folders(&e.stack(), name).map_err(NotReset::midway)?;
    if let Some(plan) = did.as_mut() {
        settle_tasks(e, name, plan)?;
    }
    if e.is_task(name) {
        e.set_task_record(name, None);
    }
    reset_note::close(&note, waits)
        .map_err(|err| {
            NotReset::midway(format!(
                "the data of {name:?} is removed, but not the note that a reset is under way: {err}"
            ))
        })
        .map(|()| did)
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
