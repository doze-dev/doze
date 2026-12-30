//! `doze why <name>`: why a service is in its state, in the app's words: what holds it
//! awake or what it is down to (`doze_display::because`), what woke it last and when, how it last stopped, and its
//! restarts. The live part comes from the daemon; the history from the journal on disk, so with doze stopped it
//! still says what happened, and says that doze is not running.

use crate::cli::args::Service;
use crate::ctx::Ctx;
use crate::notice::Notices;
use crate::output::{Done, Mode, Outcome};
use crate::paint::Paint;
use crate::stack::{self, Stack};
use crate::view::View;
use doze_control::{InstanceView, words};
use doze_display::{Event, EventKind};
use serde::Serialize;
use std::time::SystemTime;

pub(crate) fn run(ctx: &mut Ctx<'_>, mode: &Mode, a: &Service, notices: &mut Notices) -> Outcome {
    let stack = Stack::find(ctx, mode)?;
    let live = match stack.read()? {
        Some(c) => {
            let mut snap = stack::snapshot(&c)?;
            crate::shared::fold(&ctx.home, &mut snap.instances, true);
            let Some(v) = stack::declared(&snap).find(|v| v.name == a.name).cloned() else {
                return Err(stack::not_declared(&snap, &a.name));
            };
            super::status::engine_silent(ctx, std::slice::from_ref(&v), notices);
            let words_snap = words::snapshot(snap.idle_timeout.to_std(), &snap.instances);
            let mut because = doze_display::because(&words::instance(&v), &words_snap, ctx.now);
            // A row has no room for the reason; here it is the answer.
            if because == doze_display::RUNS_ON
                && let Some(up) = doze_display::stays_up(&words::instance(&v))
            {
                because = up;
            }
            let why = doze_display::first_line(&v.last_error);
            if !v.shared.is_empty() && !why.is_empty() {
                // Its row says to look elsewhere for it; here is the one that asks.
                why.clone_into(&mut because);
            }
            Some((v, because))
        }
        None => None,
    };
    if live.is_none() {
        stack::check_offline(&stack, std::slice::from_ref(&a.name))?;
    }
    let events = history(&stack, &a.name);
    let zone = crate::cmd::logs::zone(ctx);
    let said = events.iter().map(|(k, e)| Said::of(k, e, &zone)).collect();
    let mut why = Why::of(&a.name, live, said).trimmed();
    why.used_by = users(ctx, why.live.as_ref());
    why.first_start = first_start(ctx, mode, &stack, (&a.name, why.live.as_ref()));
    Ok(Done::ok(View::Why(Box::new(why))))
}

/// What a first start of it that was not finished says, and the ways out: as a start of it is refused. Nothing once it is up.
fn first_start(
    ctx: &Ctx<'_>,
    mode: &Mode,
    stack: &Stack,
    (name, live): (&str, Option<&InstanceView>),
) -> Vec<String> {
    let Ok(cfg) = crate::config::shape_of(ctx, mode, &stack.project) else {
        return Vec::new();
    };
    let mut all = doze_daemon::container::unfinished_noted(&cfg).into_iter();
    if let Some(u) = all.find(|u| u.block() == name) {
        return vec![u.happened(), u.there(), u.ways()];
    }
    let cut = match live {
        Some(v) => crate::cmd::unfinished::cut_off(&cfg, std::slice::from_ref(v)),
        None => {
            let mut r = super::status::Report::declared(super::declared::views(&cfg), ctx.now);
            r.nobody_runs(&super::stopped::left(stack, &cfg));
            crate::cmd::unfinished::cut_off(&cfg, &r.views)
        }
    };
    let cut = cut.iter().filter(|n| *n == name);
    cut.map(|_| doze_daemon::container::CUT_OFF.to_owned())
        .collect()
}

/// The projects that use the shared container `v` is, as the daemon that runs it has them.
fn users(ctx: &Ctx<'_>, v: Option<&InstanceView>) -> Vec<String> {
    let Some(v) = v.filter(|v| !v.shared.is_empty()) else {
        return Vec::new();
    };
    let all = crate::shared::all(&ctx.home).unwrap_or_default();
    let it = all.into_iter().find(|c| c.name == v.shared);
    it.map(|c| c.projects).unwrap_or_default()
}

/// The instance's events from the journal, newest last.
fn history(stack: &Stack, name: &str) -> Vec<(String, Event)> {
    let all = doze_journal::read(&stack.key.journal()).unwrap_or_default();
    // As the person came here, and as the system calls it: the daemon may have been started by either.
    let dir = &stack.project.dir;
    let real = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.clone());
    all.into_iter()
        .filter(|e| e.instance == name)
        .map(|e| {
            let ev = Event {
                time: e.time.map_or(SystemTime::UNIX_EPOCH, SystemTime::from),
                kind: EventKind::parse(&e.kind),
                instance: e.instance.clone(),
                cause: doze_display::Cause::parse(&e.cause.kind, &e.cause.by)
                    .from_folder(dir)
                    .from_folder(&real),
                took: e.took().unwrap_or_default(),
                detail: e.detail.clone(),
            };
            (e.kind, ev)
        })
        .collect()
}

/// One event, as `why` says it.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Said {
    /// The wall-clock time on this machine, `14:02:11`.
    at: String,
    kind: String,
    said: String,
}

impl Said {
    fn of(kind: &str, e: &Event, zone: &jiff::tz::TimeZone) -> Said {
        let at = crate::clock::wall(&doze_control::Timestamp::from_system_time(e.time), zone);
        Said {
            at,
            kind: kind.to_owned(),
            said: doze_display::sentence(e),
        }
    }
}

/// What `why` found.
#[derive(Debug, Clone, Serialize)]
pub struct Why {
    name: String,
    running: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    state: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    because: String,
    restarts: i64,
    /// What there is to say of a first start that was not finished, a sentence each.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    first_start: Vec<String>,
    /// The projects that use it, when it is a container that projects share.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    used_by: Vec<String>,
    /// What the journal says happened to it, oldest first (the last ten).
    events: Vec<Said>,
    #[serde(skip_serializing_if = "Option::is_none")]
    live: Option<InstanceView>,
}

/// Which shared container it is, and where any project reaches that.
fn which_one(v: &InstanceView) -> Option<String> {
    let which = doze_display::shared_as(&words::instance(v))?;
    Some(match v.shared_address.as_str() {
        "" => which,
        at => format!("{which}, one container for every project that uses it: {at}"),
    })
}

impl Why {
    /// What `why` says of `name`: its look's word (`doze_display::look`) and what holds it, while it runs.
    pub(crate) fn of(name: &str, live: Option<(InstanceView, String)>, events: Vec<Said>) -> Why {
        Why {
            name: name.to_owned(),
            running: live.is_some(),
            state: live
                .as_ref()
                .map(|(v, _)| words::look(v).word().to_owned())
                .unwrap_or_default(),
            because: live.as_ref().map(|(_, b)| b.clone()).unwrap_or_default(),
            first_start: Vec::new(),
            restarts: live.as_ref().map_or(0, |(v, _)| v.restart_count),
            events,
            used_by: Vec::new(),
            live: live.map(|(v, _)| v.to_show()),
        }
    }

    pub(crate) fn human(&self, p: Paint) -> String {
        let mut out = String::new();
        if self.running {
            out.push_str(&format!("{} is {}\n", p.bold(&self.name), self.state));
            out.push_str(&format!("  {}\n", self.because));
            if let Some(v) = &self.live {
                for c in doze_display::besides(&words::instance(v)) {
                    out.push_str(&format!("  {}\n", c.title));
                }
            }
            let error = self.live.as_ref().map_or("", |v| &v.last_error);
            if let Some(fix) = doze_display::fix(error) {
                out.push_str(&format!("  {} {}\n", p.dim("fix:"), p.cmd(fix)));
            }
            if let Some(which) = self.live.as_ref().and_then(which_one) {
                out.push_str(&format!("  {which}\n"));
            }
            if !self.used_by.is_empty() {
                out.push_str(&format!("  used by {}\n", self.used_by.join(", ")));
            }
            for said in self.live.iter().flat_map(open_files) {
                out.push_str(&format!("  {said}\n"));
            }
            let ports = self.live.iter().flat_map(|v| &v.ports);
            for said in ports.filter_map(|port| port.remark(&self.name)) {
                out.push_str(&format!("  {said}\n"));
            }
        } else {
            out.push_str(&format!(
                "{} {}\n",
                p.bold(&self.name),
                p.dim("· doze is not running; from the journal:")
            ));
        }
        // A start that was refused for it has said all of it already.
        if !doze_daemon::container::unfinished::is_refusal(&self.because) {
            for said in &self.first_start {
                out.push_str(&format!("  {said}\n"));
            }
        }
        let last = |pick: fn(&EventKind) -> bool| {
            self.events
                .iter()
                .rev()
                .find(|e| pick(&EventKind::parse(&e.kind)))
        };
        if let Some(w) = last(|k| matches!(k, EventKind::Wake)) {
            out.push_str(&format!("  {} {}\n", p.dim(&w.at), w.said));
        }
        if let Some(r) = last(|k| matches!(k, EventKind::Ready | EventKind::Failed)) {
            out.push_str(&format!("  {} {}\n", p.dim(&r.at), r.said));
        }
        if let Some(s) =
            last(|k| matches!(k, EventKind::Sleep | EventKind::Crash | EventKind::GiveUp))
        {
            out.push_str(&format!("  last stop: {} {}\n", p.dim(&s.at), s.said));
        }
        if self.running {
            let restarts = match self.restarts {
                0 => "no restarts".to_owned(),
                1 => "restarted once".to_owned(),
                n => format!("restarted {n} times"),
            };
            out.push_str(&format!("  {}\n", p.dim(&restarts)));
        }
        if self.events.is_empty() {
            out.push_str(&format!(
                "  {}\n",
                p.dim("the journal has nothing about it yet")
            ));
        }
        out
    }

    /// Keeps the last ten events.
    pub(crate) fn trimmed(mut self) -> Why {
        let extra = self.events.len().saturating_sub(10);
        self.events.drain(..extra);
        self
    }
}

/// The changed files that restart nothing, because the app has them open.
fn open_files(v: &InstanceView) -> Vec<String> {
    let one = |file: &String| {
        format!(
            "{file} changed; the app has it open for writing, so it is not restarted (doze restart {})",
            v.name
        )
    };
    let more = Some(v.open_files_more).filter(|more| *more > 0);
    let more = more.map(|more| format!("and {more} more"));
    v.open_files.iter().map(one).chain(more).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_said_with_what_to_do_about_it() {
        let said = |last_error: &str| {
            let v = InstanceView {
                name: "db".into(),
                state: "failed".into(),
                last_error: last_error.into(),
                ..InstanceView::default()
            };
            let because = doze_display::first_line(last_error).to_owned();
            Why::of("db", Some((v, because)), Vec::new()).human(Paint::new(false))
        };
        let known = said("there is no image \"postgrs\"\nfix: did you mean postgres?");
        let both = "  there is no image \"postgrs\"\n  fix: did you mean postgres?\n";
        assert!(known.contains(both), "{known}");
        let v = InstanceView {
            name: "db".into(),
            open_files: vec!["/p/x.db".into()],
            open_files_more: 2,
            ..InstanceView::default()
        };
        let why = Why::of("db", Some((v, String::new())), Vec::new()).human(Paint::new(false));
        let open = "  /p/x.db changed; the app has it open for writing, so it is not restarted (doze restart db)\n  and 2 more\n";
        assert!(why.contains(open), "{why}");
        // The row counts the conditions beside the worst; here each is said, and none twice.
        let check = |name: &str, status: &str| doze_control::CheckView {
            name: name.into(),
            status: status.into(),
            ..doze_control::CheckView::default()
        };
        let v = InstanceView {
            state: "active".into(),
            checks: vec![
                check("port taken", "warn"),
                check("offline", "bad"),
                check("old files", "warn"),
            ],
            ..InstanceView::default()
        };
        let why = Why::of("db", Some((v, "offline (and 2 more)".into())), Vec::new());
        let why = why.human(Paint::new(false));
        assert!(
            why.contains("  offline (and 2 more)\n  port taken\n  old files\n"),
            "{why}"
        );
        // Not what the program wrote.
        assert!(!said("exited (1)\npanic\nfix: it").contains("fix:"));
    }
}
