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
//! (its `run/blocks.json`), and what applying them does. The daemon reads doze.hcl once, when it starts, so a changed
//! block takes a restart, which `doze up` does (`reread.rs`); sync applies structure, not blocks. So does a module pin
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
use doze_control::{ChangeView, Connection, Error, Op, Request, Snapshot, Verb};

pub(crate) fn run(ctx: &mut Ctx<'_>, mode: &Mode, a: &Sync) -> Outcome {
    let names: Vec<String> = a.service.iter().cloned().collect();
    // The names first, as every command checks them (and doze.hcl, exit 5), before anything is asked or started.
    let stack = Stack::find(ctx, mode)?;
    stack::check_offline(&stack, &names)?;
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
    match planned(&conn, &target).map_err(|e| stack::daemon_error(&e, subject))? {
        Some(changes) => {
            if !mode.json && !mode.quiet {
                let drift = Drift::of(&stack, &cfg);
                let _ = write!(ctx.out, "{}", drift.human(mode.out()));
            }
            let plan = plan(&snap, &changes, &target);
            if a.dry.dry_run {
                return Ok(Done::ok(View::Plan(plan)));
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
    /// Each block of which only the `url` differs, by name: its kind. The daemon takes it without a restart.
    urls: Vec<(String, doze_config::Kind)>,
    unchanged: usize,
    /// Each stack-wide setting that differs, by its name in doze.hcl (`defaults`, `tls`).
    settings: Vec<String>,
    /// Each module whose doze.lock pin moved since the daemon started: its source, the version it runs, the one pinned.
    pins: Vec<(String, String, String)>,
}

/// What becomes of a `use` block: doze cannot ask the shared stack yet.
const NO_USE_YET: &str =
    "doze up refuses it: this doze cannot give a stack a part of a shared container yet";

/// Under the changes, when one of them is such a block.
const REFUSED: &str =
    "nothing here is applied while the use block is there; the running stack stays as it is";

impl Drift {
    /// The file now against the running daemon's record; nothing when there is no record to compare with.
    pub(crate) fn of(stack: &Stack, cfg: &doze_config::Config) -> Drift {
        use doze_daemon::started_pins;
        let run = stack.run_dir();
        let mut d = match doze_daemon::ctl::blocks(&run) {
            Some(then) => Drift::between(&then, &cfg.block_fingerprints()),
            None => Drift::default(),
        };
        if let Some(then) = doze_daemon::ctl::settings(&run) {
            d.settings = doze_config::differing(&then, &cfg.setting_prints());
        }
        if let Some(then) = started_pins::started(&run) {
            d.pins = started_pins::moved(&then, &started_pins::in_lock(&stack.project.lock()));
        }
        d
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
                }
                Some(t) if t.url != n.url => d.urls.push((name.clone(), n.kind)),
                Some(_) => d.unchanged += 1,
            }
        }
        for (name, t) in then.iter().filter(|(name, _)| !now.contains_key(*name)) {
            d.changes.push((name.clone(), t.kind, "removed"));
        }
        d.changes.sort_by(|a, b| a.0.cmp(&b.0));
        d
    }

    /// Why a running daemon must be restarted to read doze.hcl again, said in a line (`search is new in doze.hcl`);
    /// `None` when nothing that takes a restart differs ([`Self::urls`] does not).
    pub(crate) fn reason(&self) -> Option<String> {
        let pins = self
            .pins
            .iter()
            .map(|(source, then, now)| format!("doze.lock moved {source} from {then} to {now}"));
        let settings = self
            .settings
            .iter()
            .map(|name| format!("{name} changed in doze.hcl"));
        let all: Vec<String> = self
            .blocks_reason()
            .into_iter()
            .chain(settings)
            .chain(pins)
            .collect();
        (!all.is_empty()).then(|| all.join("; "))
    }

    /// The blocks' part of [`Self::reason`].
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

    /// Whether `name`'s block differs from the one the daemon started with.
    pub(crate) fn differs(&self, name: &str) -> bool {
        self.changes.iter().any(|(n, _, _)| n == name)
    }

    /// Whether a `use` is new or changed: `doze up` then refuses the file ([`crate::config::whole::uses`]).
    fn refused(&self) -> bool {
        let refused = |(_, kind, what): &(String, doze_config::Kind, &str)| {
            *kind == doze_config::Kind::Use && *what != "removed"
        };
        self.changes.iter().any(refused)
    }

    /// Go's section: nothing when nothing differs.
    fn human(&self, p: crate::paint::Paint) -> String {
        use doze_config::Kind;
        if self.changes.is_empty() && self.urls.is_empty() && self.settings.is_empty() {
            return self.pins_human(p);
        }
        let mut out =
            String::from("doze.hcl differs from what the running daemon started with:\n\n");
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
                // Nothing of a `use` runs here, and doze does not start a stack that has one yet.
                ("new", Kind::Use) => (p.fail("+"), NO_USE_YET),
                ("removed", Kind::Use) => (
                    p.fail("-"),
                    "no longer used here; its data is kept in the shared stack",
                ),
                (_, Kind::Use) => (p.fail("~"), NO_USE_YET),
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
        if self.refused() {
            out.push_str(&format!("\n  {}\n\n", p.dim(REFUSED)));
            out.push_str(&self.pins_human(p));
            return out;
        }
        let (when, does) = if self.changes.is_empty() && self.settings.is_empty() {
            ("  ", " has the daemon read it again (nothing restarts)")
        } else {
            (
                "  the daemon reads doze.hcl when it starts: ",
                " restarts it to apply this (data is kept)",
            )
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
        Some(pid) => crate::cmd::down::stop(pid)?,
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

    fn print(kind: Kind, fp: &str) -> BlockPrint {
        BlockPrint {
            kind,
            ty: String::new(),
            fingerprint: fp.into(),
            url: String::new(),
        }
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
        assert!(!d.differs("db"));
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
        assert!(d.differs("api") && d.differs("mail") && d.differs("old") && !d.differs("same"));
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

    /// Nothing of a `use` starts, stops or restarts here.
    #[test]
    fn a_shared_container_is_said_for_what_it_is() {
        let d = Drift {
            changes: vec![
                ("cache".into(), Kind::Use, "new"),
                ("db".into(), Kind::Use, "changed"),
                ("old".into(), Kind::Use, "removed"),
            ],
            ..Drift::default()
        };
        let said = d.human(crate::paint::Paint::new(false));
        for line in [
            "+ cache          use       new      doze up refuses it: this doze cannot give a stack a part of a shared container yet",
            "~ db             use       changed  doze up refuses it: this doze cannot give a stack a part of a shared container yet",
            "- old            use       removed  no longer used here; its data is kept in the shared stack",
        ] {
            assert!(said.contains(line), "{said}");
        }
        assert!(
            said.contains("the running stack stays as it is") && !said.contains("restarts it"),
            "{said}"
        );
        let gone = Drift {
            changes: vec![("old".into(), Kind::Use, "removed")],
            ..Drift::default()
        };
        assert!(
            gone.human(crate::paint::Paint::new(false))
                .contains("doze up restarts it to apply this")
        );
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
        assert!(!d.differs("cloud"), "a block's own drift is its block's");
    }
}
