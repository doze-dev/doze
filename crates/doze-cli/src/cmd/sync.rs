//! `doze sync [service] [-y] [--dry-run]` (Go cmd/doze/sync.go): the stack brought in line with doze.hcl, through the
//! daemon's `apply` (each module creates what is new, updates what changed, and drops what it applied before and is no
//! longer declared; a service turned off is left alone). Names are checked against doze.hcl first (exit 4).
//!
//! As Go: the change list first (the daemon's `plan` op: each module's own objects against what was applied, nothing
//! woken or written), then "no changes" and exit 0 when it is empty, else the question (a terminal; exit 9 with no
//! one to answer and no `-y`). `--dry-run` is the list. With doze stopped the daemon is started for it and stopped
//! after, as Go's own runtime was. A daemon with no `plan` op ("unknown op") is an older doze (the Go one): sync does
//! not drive it, and says that `doze down && doze up` moves the stack onto this doze.
//!
//! First of all, as Go's `renderBlocks`: which blocks of doze.hcl differ from what the running daemon started with
//! (its `run/blocks.json`), and what applying them does. The daemon reads doze.hcl once, when it starts, so an edited
//! block takes a restart, which `doze up` does (`reread.rs`). What sync would compare and apply is then the file as it was,
//! so it applies nothing, says what is not made yet, and exits 1 ([`Drift::behind`]). So does a module pin
//! doze.lock moved since (`doze modules upgrade`, a pulled lock): the daemon resolves each module's build when it starts,
//! and records the pins it read (`run/modules.pins`, doze-daemon's `started_pins`). Not against a Go daemon (its prints are
//! made another way, so every block would read as changed).

use crate::cli::args::Sync;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::{Done, Mode, Outcome};
use crate::plan::{Op as Step, Plan};
use crate::stack::{self, Stack};
use crate::view::View;
use doze_control::{Build, ChangeView, Connection, Error, Op, Request, Snapshot, Verb};
use doze_order::Order;

pub(crate) fn run(ctx: &mut Ctx<'_>, mode: &Mode, a: &Sync) -> Outcome {
    let names: Vec<String> = a.service.iter().cloned().collect();
    // The names first, as every command checks them (and doze.hcl, exit 5), before anything is asked or started.
    let stack = Stack::find(ctx, mode)?;
    stack::check_offline(&stack, &names)?;
    crate::cmd::shares::settled(ctx, &stack.loader.shape(&stack.project)?)?;
    let mut spawned = false;
    let done = synced(ctx, mode, a, &names, &mut spawned);
    if spawned {
        // Started by this sync (not one another doze started meanwhile): stopped again, as Go's own runtime stopped
        // everything it ran. Also after a Ctrl-C at the question, which reads as "no".
        let stopped = stop(ctx, &stack);
        let done = done?;
        stopped?;
        return Ok(done);
    }
    done
}

/// Everything after the daemon is there: the plan, the question, the apply. `spawned` says whether this run started
/// the daemon, as soon as it is known.
fn synced(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    a: &Sync,
    names: &[String],
    spawned: &mut bool,
) -> Outcome {
    let target = a.service.clone().unwrap_or_default();
    let (stack, cfg, conn, started) =
        crate::cmd::env::opened_spawned(ctx, mode, names, "doze sync")?;
    *spawned = started;
    // With a daemon this run started, Ctrl-C (at the question, or while the plan is made) ends the sync, not doze: the
    // daemon is stopped before doze exits. A second Ctrl-C still ends doze at once.
    let interrupt = if started {
        ctx.host.watch_interrupt()
    } else {
        doze_os::interrupt::Interrupt::never()
    };
    let snap = stack::snapshot(&conn)?;
    let subject = (!target.is_empty()).then_some(target.as_str());
    let mut behind = None;
    match planned(&conn, &target).map_err(|e| stack::daemon_error(&e, subject))? {
        Some(changes) => {
            // One that this run started read the file just now.
            if !started {
                let drift = Drift::of(&stack, &cfg, &conn).about(&target);
                if !mode.json && !mode.quiet {
                    let _ = write!(ctx.out, "{}", drift.human(mode.out()));
                }
                behind = drift.behind();
            }
            let plan = plan(&snap, &changes, &target);
            if a.dry.dry_run {
                return Ok(Done {
                    view: View::Plan(plan),
                    problem: behind,
                });
            }
            if let Some(d) = behind {
                return Err(d.note("nothing was applied"));
            }
            if changes.is_empty() {
                let line = "no changes — declared structure is up to date\n";
                return Ok(Done::ok(View::Raw(line.to_owned())));
            }
            if !mode.json {
                let _ = write!(ctx.out, "{}", plan.steps(mode.out()));
                let _ = ctx.out.flush();
            }
            if interrupt.raised()
                || (!mode.yes && !confirm(ctx, mode, &target, "Apply these changes?", &interrupt)?)
                || interrupt.raised()
            {
                return Ok(cancelled(ctx));
            }
        }
        None => return Err(older_daemon()),
    }
    conn.run_verb(Verb::Sync, &target)
        .map_err(|e| stack::daemon_error(&e, subject))?;
    let line = format!("{} sync complete", mode.out().ok("✓"));
    Ok(Done::ok(View::Raw(format!("{line}\n"))))
}

/// How doze.hcl's blocks differ from the ones the running daemon started with (Go `diffBlocks`).
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Drift {
    /// Each block that differs, by name: its kind and how (`changed`, `new`, `removed`).
    changes: Vec<(String, doze_config::Kind, &'static str)>,
    /// What a changed module block, by name, makes that it did not when the daemon started (`bucket receipts`).
    makes: Vec<(String, String)>,
    /// Each block of which only the `url` differs, by name: its kind. The daemon takes it without a restart.
    urls: Vec<(String, doze_config::Kind)>,
    unchanged: usize,
    /// Each stack-wide setting that differs, by its name in doze.hcl (`defaults`, `tls`).
    settings: Vec<String>,
    /// Each module whose doze.lock pin moved since the daemon started: its source, the version it runs, the one pinned.
    pins: Vec<(String, String, String)>,
    /// The containers of doze.hcl that projects share.
    shared: Vec<String>,
    /// Why its shared containers are reached elsewhere than it was told ([`Self::with_moved`]).
    moved: Vec<String>,
    /// It is the project's `.env` that was edited since, and doze.hcl was not.
    dotenv: bool,
    /// The daemon is another doze's, and its record cannot say what was edited: who started it, in words.
    another: Option<String>,
}

impl Drift {
    /// The file now against the record of the daemon that answers on `conn`; nothing when there is no record to compare
    /// with.
    pub(crate) fn of(stack: &Stack, cfg: &doze_config::Config, conn: &Connection) -> Drift {
        use doze_daemon::started_pins;
        let run = stack.run_dir();
        let mut d = match doze_daemon::ctl::blocks(&run) {
            Some(then) => Drift::between(&then, &cfg.block_fingerprints()),
            None => Drift::default(),
        };
        let shared = cfg.instances.iter().filter(|i| i.shared().is_some());
        d.shared = shared.map(|i| i.name.clone()).collect();
        if let Some(then) = doze_daemon::ctl::settings(&run) {
            d.settings = doze_config::differing(&then, &cfg.setting_prints());
        }
        d.dotenv = dotenv_alone(stack, &run);
        if let Some(then) = started_pins::started(&run) {
            d.pins = started_pins::moved(&then, &started_pins::in_lock(&stack.project.lock()));
        }
        d.recorded_by(conn.daemon(), &crate::ctx::build())
    }

    /// With what the record of the doze that `said` who it is can tell. A print holds good within one build
    /// (`doze_config::fingerprint`): another one makes others of the same file, so what "changed" is no edit anybody made.
    /// The daemon still starts again, on this doze; which blocks are in the file is known by their names.
    fn recorded_by(mut self, said: Option<&Build>, own: &Build) -> Drift {
        let edited = |(_, _, what): &(String, doze_config::Kind, &str)| *what == "changed";
        if said == Some(own) || !(self.changes.iter().any(edited) || !self.settings.is_empty()) {
            return self;
        }
        self.changes.retain(|c| !edited(c));
        self.makes.clear();
        self.settings.clear();
        self.urls.clear();
        self.unchanged = 0;
        self.dotenv = false;
        self.another = Some(match said.map(|b| b.version.as_str()) {
            None | Some("") => "an older doze started it".to_owned(),
            Some(v) if v == own.version => "another build of doze started it".to_owned(),
            Some(v) => format!("doze {v} started it, and this is {}", own.version),
        });
        self
    }

    /// With each shared container that is reached elsewhere now, in words: its apps start again to be told.
    pub(crate) fn with_moved(self, moved: Vec<String>) -> Drift {
        Drift { moved, ..self }
    }

    fn between(
        then: &std::collections::BTreeMap<String, doze_config::BlockPrint>,
        now: &std::collections::BTreeMap<String, doze_config::BlockPrint>,
    ) -> Drift {
        let mut d = Drift::default();
        for (name, n) in now {
            match then.get(name) {
                None => d.changes.push((name.clone(), n.kind, "new")),
                Some(t) if t.fingerprint != n.fingerprint => {
                    d.changes.push((name.clone(), n.kind, "changed"));
                    let new = n.makes.iter().filter(|m| !t.makes.contains(m));
                    d.makes.extend(new.map(|m| (name.clone(), m.clone())));
                }
                Some(t) if t.url != n.url => d.urls.push((name.clone(), n.kind)),
                Some(_) => d.unchanged += 1,
            }
        }
        for (name, t) in then.iter().filter(|(name, _)| !now.contains_key(*name)) {
            d.changes.push((name.clone(), t.kind, "removed"));
        }
        d.changes.order_by(|a, b| a.0.cmp(&b.0));
        d
    }

    /// Why a running daemon must be restarted to read doze.hcl again, said in a line (`search is new in doze.hcl`);
    /// `None` when nothing that takes a restart differs ([`Self::urls`] does not).
    pub(crate) fn reason(&self) -> Option<String> {
        let pins = self
            .pins
            .iter()
            .map(|(source, then, now)| format!("doze.lock moved {source} from {then} to {now}"));
        let blocks = self.changes.iter().map(|(name, _, _)| name.as_str());
        let settings = self.settings.iter().map(String::as_str);
        let mut all: Vec<String> = if self.dotenv {
            let read: Vec<&str> = settings.chain(blocks).collect();
            let said = (!read.is_empty()).then(|| format!(".env changed ({})", read.join(", ")));
            said.into_iter().collect()
        } else {
            let settings = settings.map(setting_reason);
            let another = self.another.clone().into_iter();
            another
                .chain(self.blocks_reason())
                .chain(settings)
                .collect()
        };
        all.extend(pins);
        all.extend(self.moved.iter().cloned());
        (!all.is_empty()).then(|| all.join("; "))
    }

    /// What of it is about the block `target`, and the whole stack; empty: all of it.
    fn about(mut self, target: &str) -> Drift {
        if !target.is_empty() {
            self.changes.retain(|(name, ..)| name == target);
            self.urls.retain(|(name, _)| name == target);
            self.makes.retain(|(name, _)| name == target);
        }
        self
    }

    /// Why nothing is applied to the running daemon: it does not have what doze.hcl says now. `None`: it has.
    fn behind(&self) -> Option<Diagnostic> {
        let makes: Vec<&str> = self.makes.iter().map(|(_, made)| made.as_str()).collect();
        let not_yet = match makes.as_slice() {
            [] => None,
            [one] => Some(format!("{one} is not made yet")),
            [all @ .., last] => Some(format!("{} and {last} are not made yet", all.join(", "))),
        };
        let urls = || Some(format!("{} changed in {}", self.urls()?, self.file()));
        let why = self.reason().or_else(urls)?;
        let d = match not_yet {
            Some(what) => Diagnostic::new(ids::EDITED_SINCE, what).note(why),
            None => Diagnostic::new(
                ids::EDITED_SINCE,
                format!("{why}, and the running stack does not have that yet"),
            ),
        };
        Some(d.fix("doze up"))
    }

    /// The file that was edited.
    pub(crate) fn file(&self) -> &'static str {
        match self.dotenv {
            true => doze_config::dotenv::NAME,
            false => "doze.hcl",
        }
    }

    /// The blocks' part of [`Self::reason`], when doze.hcl was edited.
    fn blocks_reason(&self) -> Option<String> {
        let word = |what: &str| match what {
            "new" => "is new in doze.hcl",
            "removed" => "was taken out of doze.hcl",
            _ => "changed in doze.hcl",
        };
        match self.changes.as_slice() {
            [] => None,
            [(name, _, what)] => Some(format!("{name} {}", word(what))),
            all => Some(format!(
                "doze.hcl changed since it started ({})",
                all.iter()
                    .map(|(n, _, w)| format!("{n} {w}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }

    /// Whose `url` alone changed, said as a person would (`db's url`, `the urls of cache, db`); `None` when no block's
    /// did.
    pub(crate) fn urls(&self) -> Option<String> {
        match self.urls.as_slice() {
            [] => None,
            [(name, _)] => Some(format!("{name}'s url")),
            all => {
                let names: Vec<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
                Some(format!("the urls of {}", names.join(", ")))
            }
        }
    }

    /// Go's section: nothing when nothing differs.
    fn human(&self, p: crate::paint::Paint) -> String {
        let another = self.another.as_ref().map(|another| {
            let up = p.cmd("doze up");
            format!("{another}: {up} restarts the stack on this one (data is kept)\n\n")
        });
        another.unwrap_or_default() + &self.edits_human(p)
    }

    /// What was edited since the daemon started, block by block.
    fn edits_human(&self, p: crate::paint::Paint) -> String {
        use doze_config::Kind;
        if self.changes.is_empty() && self.urls.is_empty() && self.settings.is_empty() {
            return self.pins_human(p);
        }
        let mut out = format!(
            "{} differs from what the running daemon started with:\n\n",
            self.file()
        );
        for name in &self.settings {
            out.push_str(&format!(
                "  {} {name:<14} {:<9} {:<8} {}\n",
                p.warn("~"),
                "stack",
                "changed",
                p.dim("the whole stack restarts with it")
            ));
        }
        for (name, kind, what) in &self.changes {
            let (sym, effect) = match (*what, kind) {
                ("new", _) if self.shared.contains(name) => (
                    p.ok("+"),
                    "shared with other projects; starts when something uses it",
                ),
                (_, Kind::Container) if self.shared.contains(name) => (
                    p.warn("~"),
                    "shared with other projects; doze up says what happens to its data",
                ),
                ("new", _) => (p.ok("+"), "starts when something uses it"),
                ("removed", _) => (p.fail("-"), "stops; its data is kept"),
                (_, Kind::Module) => (p.warn("~"), "restarts, and its structure is re-applied"),
                (_, Kind::Task) => (p.warn("~"), "runs again if its inputs changed"),
                _ => (p.warn("~"), "restarts"),
            };
            out.push_str(&format!(
                "  {sym} {name:<14} {:<9} {what:<8} {}\n",
                kind.as_str(),
                p.dim(effect)
            ));
            for (_, made) in self.makes.iter().filter(|(of, _)| of == name) {
                out.push_str(&format!("      {} {made}\n", p.ok("+")));
            }
        }
        for (name, kind) in &self.urls {
            out.push_str(&format!(
                "  {} {name:<14} {:<9} {:<8} {}\n",
                p.warn("~"),
                kind.as_str(),
                "changed",
                p.dim("its url alone: said anew, and it is not restarted for it")
            ));
        }
        if self.unchanged > 0 {
            let s = if self.unchanged == 1 { "" } else { "s" };
            out.push_str(&format!("\n  {} block{s} unchanged\n", self.unchanged));
        }
        let starts = format!("  the daemon reads {} when it starts: ", self.file());
        let (when, does) = match self.changes.is_empty() && self.settings.is_empty() {
            true => ("  ", " has the daemon read it again (nothing restarts)"),
            false => (starts.as_str(), " restarts it to apply this (data is kept)"),
        };
        out.push_str(&format!(
            "\n{}{}{}\n\n",
            p.dim(when),
            p.cmd("doze up"),
            p.dim(does)
        ));
        out.push_str(&self.pins_human(p));
        out
    }

    /// The modules doze.lock pins other than the running daemon's: nothing when none moved.
    fn pins_human(&self, p: crate::paint::Paint) -> String {
        if self.pins.is_empty() {
            return String::new();
        }
        let mut out = String::from(
            "doze.lock pins other module builds than the running daemon started with:\n\n",
        );
        for (source, then, now) in &self.pins {
            out.push_str(&format!(
                "  {} {source:<14} {then} → {now}  {}\n",
                p.warn("~"),
                p.dim("its services restart on it")
            ));
        }
        out.push_str(&format!(
            "\n{}{}{}\n\n",
            p.dim("  the daemon reads doze.lock when it starts: "),
            p.cmd("doze up"),
            p.dim(" restarts it to apply this (data is kept)")
        ));
        out
    }
}

/// Why a setting that differs takes a restart. Names are turned on by the machine's set-up as well as in doze.hcl.
fn setting_reason(name: &str) -> String {
    match name {
        "names" => ".doze names were turned on or off".to_owned(),
        name => format!("{name} changed in doze.hcl"),
    }
}

/// Whether the project's `.env` was saved after the daemon whose folder is `run` read it, and none of the config's own
/// files was: by their times, as the app tells it.
fn dotenv_alone(stack: &Stack, run: &doze_daemon::ctl::RunDir) -> bool {
    let saved = |p: &std::path::Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let Some(read) = saved(&run.blocks_file()) else {
        return false;
    };
    let after = |p: &std::path::Path| saved(p).is_some_and(|t| t > read);
    let dotenv = stack
        .project
        .config
        .with_file_name(doze_config::dotenv::NAME);
    let own = stack.loader.files(&stack.project).unwrap_or_default();
    after(&dotenv) && !own.iter().any(|f| after(f))
}

/// The daemon's change list for `target` (empty: the stack), or `None` from a daemon without the `plan` op (Go's).
pub(crate) fn planned(conn: &Connection, target: &str) -> Result<Option<Vec<ChangeView>>, Error> {
    match conn.call(Request::on(Op::Plan, target)) {
        Ok(r) => Ok(Some(r.changes)),
        Err(Error::Daemon { message, .. }) if message.starts_with("unknown op") => Ok(None),
        Err(e) => Err(e),
    }
}

/// The change list as a plan: a group per instance (`db (postgres)`), a step per object (`+ database shop`), in the
/// order apply makes them; each declared module that would not change is listed as having nothing to change.
pub(crate) fn plan(snap: &Snapshot, changes: &[ChangeView], target: &str) -> Plan {
    let title = |name: &str| match stack::declared(snap).find(|v| v.name == name) {
        Some(v) if !v.engine.is_empty() => format!("{name} ({})", v.engine),
        _ => name.to_owned(),
    };
    let mut plan = Plan::new(if target.is_empty() {
        "doze sync".to_owned()
    } else {
        format!("doze sync {target}")
    });
    for c in changes {
        let step = match c.change.as_str() {
            "create" => Step::Add,
            "delete" => Step::Remove,
            _ => Step::Change,
        };
        plan.step(
            &title(&c.instance),
            step,
            format!("{} {}", c.kind, c.name),
            "",
        );
    }
    let quiet = stack::declared(snap).filter(|v| {
        v.kind == "module"
            && doze_control::words::look(v) != doze_display::Look::Off
            && (target.is_empty() || v.name == target)
            && !changes.iter().any(|c| c.instance == v.name)
    });
    for v in quiet {
        plan.unchanged(&title(&v.name));
    }
    plan
}

/// Asks on a terminal; refuses where no one can answer (exit 9).
fn confirm(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    target: &str,
    question: &str,
    interrupt: &doze_os::interrupt::Interrupt,
) -> Result<bool, Diagnostic> {
    if ctx.interactive() && !mode.json {
        let _ = write!(ctx.err, "{question} [y/N] ");
        let _ = ctx.err.flush();
        if let Some(yes) = ctx.host.ask_or(interrupt) {
            return Ok(yes);
        }
    }
    Err(Diagnostic::new(
        ids::NEEDS_YES,
        "sync needs confirmation and no one can answer here",
    )
    .note("it drops what was applied before and is no longer declared")
    .fix(format!("doze sync -y {target}").trim_end().to_owned()))
}

fn cancelled(ctx: &mut Ctx<'_>) -> Done {
    let _ = writeln!(ctx.out, "sync cancelled");
    Done::ok(View::Silent)
}

/// A daemon that cannot say what would change (no `plan` op): an older doze, which sync does not drive.
fn older_daemon() -> Diagnostic {
    Diagnostic::new(
        ids::DAEMON_REFUSED,
        "this stack's daemon is an older doze (it has no plan op); sync does not drive it",
    )
    .fix("doze down && doze up runs the stack on this doze")
}

/// Stops the daemon this sync started, and clears what it left.
pub(crate) fn stop(ctx: &mut Ctx<'_>, stack: &Stack) -> Result<(), Diagnostic> {
    let _lock = stack::lock(ctx, stack)?;
    // Its files are cleared only once it is known stopped: a daemon that is not identified (or not ours to signal) keeps
    // them, and is named, rather than being orphaned by a cleared socket.
    let stopped = match crate::cmd::down::identify(&stack.key) {
        Some(pid) => crate::cmd::down::stop(&stack.key, pid, &mut crate::cmd::down::on(ctx))?,
        None => stack.open(std::time::Duration::from_secs(1))?.is_none(),
    };
    if !stopped {
        return Err(Diagnostic::new(
            ids::DAEMON_REFUSED,
            "the daemon started for this sync could not be stopped",
        )
        .fix("doze down"));
    }
    crate::cmd::down::clear(&crate::cmd::down::leftovers(&stack.key));
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use doze_config::{BlockPrint, Kind};
    use std::collections::BTreeMap;

    /// Whether `name`'s block differs from the one the daemon started with.
    fn differs(d: &Drift, name: &str) -> bool {
        d.changes.iter().any(|(n, _, _)| n == name)
    }

    fn print(kind: Kind, fp: &str) -> BlockPrint {
        BlockPrint {
            kind,
            ty: String::new(),
            fingerprint: fp.into(),
            url: String::new(),
            makes: Vec::new(),
        }
    }

    /// Every state: nothing edited is up to date, and nothing else is.
    #[test]
    fn what_was_edited_is_never_up_to_date() {
        let module = |fp: &str, makes: &[&str]| BlockPrint {
            makes: makes.iter().map(|m| (*m).to_owned()).collect(),
            ..print(Kind::Module, fp)
        };
        let then: BTreeMap<_, _> = [("aws".to_owned(), module("1", &["bucket a"]))].into();
        let said = |now: BlockPrint, target: &str| {
            let now = [("aws".to_owned(), now)].into();
            let d = Drift::between(&then, &now).about(target).behind()?;
            assert_eq!(
                (d.id, d.fix.as_deref()),
                (ids::EDITED_SINCE, Some("doze up"))
            );
            Some(d.message)
        };
        assert_eq!(said(module("1", &["bucket a"]), ""), None);
        let more = module("2", &["bucket a", "bucket b", "queue c"]);
        for target in ["", "aws"] {
            assert_eq!(
                said(more.clone(), target).as_deref(),
                Some("bucket b and queue c are not made yet")
            );
        }
        assert_eq!(said(more, "web"), None, "another block's edit");
        assert_eq!(
            said(module("2", &["bucket a", "bucket b"]), "").as_deref(),
            Some("bucket b is not made yet")
        );
        assert_eq!(
            said(module("2", &[]), "").as_deref(),
            Some("aws changed in doze.hcl, and the running stack does not have that yet")
        );
        let url = BlockPrint {
            url: "new".into(),
            ..module("1", &["bucket a"])
        };
        assert_eq!(
            said(url, "").as_deref(),
            Some("aws's url changed in doze.hcl, and the running stack does not have that yet")
        );
    }

    /// A `url` edit is said, and is no reason to restart; beside one that is, the restart takes both.
    #[test]
    fn a_url_alone_is_no_reason_to_restart() {
        let at = |fp: &str, url: &str| BlockPrint {
            url: url.into(),
            ..print(Kind::Container, fp)
        };
        let then: BTreeMap<_, _> = [("db".to_owned(), at("1", "a"))].into();
        let now: BTreeMap<_, _> = [("db".to_owned(), at("1", "b"))].into();
        let d = Drift::between(&then, &now);
        assert_eq!((d.reason(), d.urls().as_deref()), (None, Some("db's url")));
        assert!(!differs(&d, "db"));
        assert_eq!(
            d.human(crate::paint::Paint::new(false)),
            "doze.hcl differs from what the running daemon started with:\n\n  \
             ~ db             container changed  its url alone: said anew, and it is not restarted for it\n\n  \
             doze up has the daemon read it again (nothing restarts)\n\n"
        );
        let now: BTreeMap<_, _> = [("db".to_owned(), at("2", "b"))].into();
        let d = Drift::between(&then, &now);
        assert_eq!(d.reason().as_deref(), Some("db changed in doze.hcl"));
        assert_eq!(d.urls(), None);
        let two = [
            ("cache".to_owned(), at("1", "a")),
            ("db".to_owned(), at("1", "a")),
        ];
        let now = two.clone().map(|(n, p)| {
            (
                n,
                BlockPrint {
                    url: String::new(),
                    ..p
                },
            )
        });
        let d = Drift::between(&two.into(), &now.into());
        assert_eq!(d.urls().as_deref(), Some("the urls of cache, db"));
    }

    /// A stack-wide setting is a reason to restart whatever the blocks say, and is said by its name.
    #[test]
    fn a_stack_wide_setting_that_changed_is_a_reason_to_restart() {
        let d = Drift {
            settings: vec!["defaults".into()],
            urls: vec![("db".into(), Kind::Container)],
            ..Drift::default()
        };
        assert_eq!(d.reason().as_deref(), Some("defaults changed in doze.hcl"));
        let env = Drift {
            dotenv: true,
            changes: vec![("db".into(), Kind::Container, "changed")],
            settings: vec!["defaults".into()],
            ..Drift::default()
        };
        assert_eq!(env.reason().as_deref(), Some(".env changed (defaults, db)"));
        let said = env.human(crate::paint::Paint::new(false));
        assert!(
            said.starts_with(".env differs from what")
                && said.contains("the daemon reads .env when it starts"),
            "{said}"
        );
        let text = d.human(crate::paint::Paint::new(false));
        assert!(
            text.contains("~ defaults       stack     changed  the whole stack restarts with it\n")
                && text.contains("doze up restarts it to apply this"),
            "{text}"
        );
    }

    /// Go's suite (`TestSyncNamesTheBlocksThatDifferFromTheRunningDaemon`): a changed, a new and a removed block, one
    /// unchanged, and how to apply them.
    #[test]
    fn the_blocks_that_differ_are_named_with_what_applying_them_does() {
        let then: BTreeMap<_, _> = [
            ("api".to_owned(), print(Kind::App, "1")),
            ("old".to_owned(), print(Kind::App, "2")),
            ("same".to_owned(), print(Kind::App, "3")),
        ]
        .into();
        let now: BTreeMap<_, _> = [
            ("api".to_owned(), print(Kind::App, "9")),
            ("mail".to_owned(), print(Kind::Service, "4")),
            ("same".to_owned(), print(Kind::App, "3")),
        ]
        .into();
        let d = Drift::between(&then, &now);
        assert!(
            differs(&d, "api") && differs(&d, "mail") && differs(&d, "old") && !differs(&d, "same")
        );
        let text = d.human(crate::paint::Paint::new(false));
        assert_eq!(
            text,
            "doze.hcl differs from what the running daemon started with:\n\n  \
             ~ api            app       changed  restarts\n  \
             + mail           service   new      starts when something uses it\n  \
             - old            app       removed  stops; its data is kept\n\n  \
             1 block unchanged\n\n  \
             the daemon reads doze.hcl when it starts: doze up restarts it to apply this (data is kept)\n\n"
        );
        assert_eq!(
            Drift::between(&then, &then).human(crate::paint::Paint::new(false)),
            ""
        );
    }

    /// Nothing of a shared container runs here, and what becomes of its data is `doze up`'s to say.
    #[test]
    fn a_shared_container_is_said_to_be_one() {
        let d = Drift {
            changes: vec![
                ("cache".into(), Kind::Container, "new"),
                ("db".into(), Kind::Container, "changed"),
                ("old".into(), Kind::Container, "removed"),
            ],
            shared: vec!["cache".into(), "db".into()],
            ..Drift::default()
        };
        let said = d.human(crate::paint::Paint::new(false));
        for line in [
            "+ cache          container new      shared with other projects; starts when something uses it",
            "~ db             container changed  shared with other projects; doze up says what happens to its data",
            "- old            container removed  stops; its data is kept",
        ] {
            assert!(said.contains(line), "{said}");
        }
        assert!(said.contains("doze up restarts it to apply this"), "{said}");
    }

    /// A daemon that another doze started made its prints its own way: no edit is claimed that nobody made. It starts again
    /// all the same, and a block that is new or gone is still said.
    #[test]
    fn what_another_doze_recorded_is_not_taken_for_an_edit() {
        let build = |version: &str, commit: &str| Build {
            version: version.into(),
            protocol: 2,
            commit: commit.into(),
        };
        let own = build("v0.5.0", "b");
        let drift = |also: Option<(String, Kind, &'static str)>| Drift {
            changes: [("db".to_owned(), Kind::Container, "changed")]
                .into_iter()
                .chain(also)
                .collect(),
            settings: vec!["defaults".into()],
            unchanged: 3,
            ..Drift::default()
        };
        let by = |said: Option<&Build>| drift(None).recorded_by(said, &own);
        for (said, why) in [
            (
                Some(build("v0.4.0", "a")),
                "doze v0.4.0 started it, and this is v0.5.0",
            ),
            (
                Some(build("v0.5.0", "a")),
                "another build of doze started it",
            ),
            (Some(build("", "")), "an older doze started it"),
            (None, "an older doze started it"),
        ] {
            let d = by(said.as_ref());
            assert_eq!(d.reason().as_deref(), Some(why));
            assert_eq!(
                d.human(crate::paint::Paint::new(false)),
                format!("{why}: doze up restarts the stack on this one (data is kept)\n\n")
            );
        }
        assert_eq!(by(Some(&own)), drift(None), "its own record is believed");
        let old = build("v0.4.0", "a");
        let new = drift(Some(("mail".into(), Kind::Service, "new")));
        let d = new.recorded_by(Some(&old), &own);
        assert_eq!(
            d.reason().as_deref(),
            Some("doze v0.4.0 started it, and this is v0.5.0; mail is new in doze.hcl")
        );
        assert!(d.human(crate::paint::Paint::new(false)).contains("+ mail"));
        // Nothing differs: nothing to restart for, whoever started it.
        let same = Drift::default().recorded_by(Some(&old), &own);
        assert_eq!(same.reason(), None);
    }

    #[test]
    fn a_module_pin_moved_in_the_lock_is_a_reason_to_restart_and_is_said() {
        let mut d = Drift {
            pins: vec![("doze/aws".into(), "0.3.10".into(), "0.3.11".into())],
            ..Drift::default()
        };
        assert_eq!(
            d.reason().as_deref(),
            Some("doze.lock moved doze/aws from 0.3.10 to 0.3.11")
        );
        assert_eq!(
            d.human(crate::paint::Paint::new(false)),
            "doze.lock pins other module builds than the running daemon started with:\n\n  \
             ~ doze/aws       0.3.10 → 0.3.11  its services restart on it\n\n  \
             the daemon reads doze.lock when it starts: doze up restarts it to apply this (data is kept)\n\n"
        );
        d.changes.push(("search".into(), Kind::Container, "new"));
        assert_eq!(
            d.reason().as_deref(),
            Some("search is new in doze.hcl; doze.lock moved doze/aws from 0.3.10 to 0.3.11")
        );
        assert!(!differs(&d, "cloud"), "a block's own drift is its block's");
    }
}
