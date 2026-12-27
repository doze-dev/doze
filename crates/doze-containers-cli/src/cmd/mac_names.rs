//! `.doze` names on a Mac that has only `dzc`: offered by `install`, checked and offered again by `doctor`, taken away by
//! `uninstall` when nothing else uses them. The setup, its checks and its repair are doze's own (doze-names,
//! doze-doctor): this says when they run and hands them to the host ([`crate::Host::names_plan`]).
//!
//! A password is asked for only after a person said yes, and only where one can be asked. A machine where Doze set the
//! names up needs nothing here, and nothing is done.

use super::Run;
use crate::out::Outcome;
use crate::render::socket::Changed;
use doze_containers_view::doctor::{Check, State};
use doze_containers_view::names_setup::{self as words, Asks, Missing, There};
use doze_containers_view::{Here, Line, Problem, problem::codes};
use doze_display::Tone;
use doze_doctor::repair::{self, Kind, Repair};
use doze_doctor::{Machine, names, others, unasked};
use doze_names::setup::{NetdState, Plan, Refused, pasteable};
use std::path::PathBuf;

/// How it went when names were looked at, for `install` and `doctor` to say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Went {
    /// Not this program's to set up, or switched off.
    NotOurs,
    /// Everything was in place already.
    Already,
    /// A person said yes and it is in place; each part, as it came out.
    On(Vec<String>),
    /// The same, but the certificate was not trusted, so https is not: macOS's own window was closed, or why else.
    OnUntrusted(Option<String>),
    /// The names are in place, put there now or before (`ran`), and https cannot be: the certificate authority is
    /// there and cannot be used.
    NoHttps { why: String, ran: bool },
    /// A person said no, or there was no one to ask: names are as they were.
    Off,
    /// It cannot be set up here (another Doze home's names are), and nothing was asked: said, and no failure.
    Cannot(String),
    /// It ran, or tried to, and something is still missing.
    Failed(String, Vec<String>),
}

impl Went {
    /// Its word in a document.
    pub(crate) fn word(&self) -> &'static str {
        match self {
            Went::NotOurs => "notChecked",
            Went::Already => "already",
            Went::On(_) => "on",
            Went::OnUntrusted(_) => "onUntrusted",
            Went::NoHttps { .. } => "noHttps",
            Went::Off => "off",
            Went::Cannot(_) => "cannot",
            Went::Failed(..) => "failed",
        }
    }

    /// The lines under `install`'s own.
    pub(crate) fn lines(&self, x: &Run<'_, '_>) -> Vec<Line> {
        let mut out = self.said(x);
        let turned_on = matches!(
            self,
            Went::On(_) | Went::OnUntrusted(_) | Went::NoHttps { ran: true, .. }
        );
        if turned_on && named_before(x) {
            out.push(Line::new().dim(format!("·  {}", words::running_ones())));
        }
        out
    }

    fn said(&self, x: &Run<'_, '_>) -> Vec<Line> {
        let tick = |s: String| Line::new().good("✓").text(format!("  {s}"));
        match self {
            Went::NotOurs => Vec::new(),
            Went::Already => vec![tick(words::on_already())],
            Went::On(_) => vec![tick(words::on())],
            Went::OnUntrusted(why) => vec![
                Line::new()
                    .span(Tone::Warn, "!")
                    .text(format!("  {}", words::on_untrusted(why.as_deref(), x.inv))),
            ],
            Went::NoHttps { why, .. } => vec![
                Line::new()
                    .span(Tone::Warn, "!")
                    .text(format!("  {}", words::no_https(why))),
            ],
            Went::Off => {
                let said = if x.io.host.names_here(&x.io.home).named() {
                    words::as_they_were(x.inv)
                } else {
                    words::off(x.inv)
                };
                vec![Line::new().dim(format!("·  {said}"))]
            }
            Went::Cannot(why) => vec![
                Line::new()
                    .span(Tone::Warn, "!")
                    .text(format!("  {}", words::cannot(why))),
            ],
            Went::Failed(why, parts) => std::iter::once(
                Line::new()
                    .span(Tone::Bad, "✗")
                    .text(format!("  {}", words::cannot(why))),
            )
            .chain(parts.iter().map(|p| Line::of(format!("   {p}"))))
            .collect(),
        }
    }

    /// The exit code's reason, when it failed.
    pub(crate) fn problem(&self, x: &Run<'_, '_>) -> Option<Problem> {
        match self {
            Went::Failed(why, _) => Some(
                Problem::new(codes::ENGINE_MACHINE, words::cannot(why)).fix(x.inv.cmd("doctor")),
            ),
            _ => None,
        }
    }
}

/// The machine, when names are this program's to look after and not switched off.
fn machine(x: &Run<'_, '_>) -> Option<Machine> {
    look(x).filter(|m| !m.zone_off)
}

/// The machine, switched off or not. An older daemon of a doze that is used here is that doze's to update: this
/// program would put its own in its place, that doze its own again, and so on, a password each time.
fn look(x: &Run<'_, '_>) -> Option<Machine> {
    let mut m = x.io.host.names_machine(&x.io.home)?;
    m.setup.leaves_older = others::doze_here(&m, &places(x));
    Some(m)
}

/// Where another program that uses the names may be: the person's `PATH`, the folder doze's installer was told, the
/// one it uses else, and the two folders of apps.
fn places(x: &Run<'_, '_>) -> others::Places {
    let home = x.person_home().map(PathBuf::from);
    let mut bins: Vec<PathBuf> =
        x.io.var("PATH")
            .map(|p| std::env::split_paths(&p).collect())
            .unwrap_or_default();
    bins.extend(x.io.var("DOZE_INSTALL_DIR").map(PathBuf::from));
    bins.extend(home.as_ref().map(|h| h.join(".local/bin")));
    let mut apps = vec![x.io.host.system_file("/Applications")];
    apps.extend(home.map(|h| h.join("Applications")));
    others::Places { apps, bins }
}

/// Whether a container that runs has its name from before names worked here.
fn named_before(x: &Run<'_, '_>) -> bool {
    let names = doze_names::peek(&x.io.home);
    names
        .entries()
        .any(|(host, _)| names.at_localhost(doze_names::Net::native(), host))
}

/// Whether anything of the setup is on this machine.
fn present(m: &Machine) -> bool {
    m.setup.remains()
}

/// What the repair would do, as the question says it; `None`: nothing.
fn missing(m: &Machine, r: &Repair) -> Option<Missing> {
    let has = |k: Kind| r.parts.iter().any(|p| p.kind == k);
    if has(Kind::Names) {
        let there = match m.setup.netd_state() {
            _ if !present(m) => There::Nothing,
            NetdState::Old(_) => There::Older,
            _ => There::Partly,
        };
        Some(Missing::Names {
            there,
            https: has(Kind::Https),
        })
    } else if has(Kind::Https) {
        Some(Missing::Https)
    } else {
        has(Kind::Forget).then_some(Missing::OldCertificate)
    }
}

/// Offers what is missing and, on a yes, sets it up behind one password.
pub(crate) fn turn_on(x: &mut Run<'_, '_>) -> Went {
    let Some(m) = machine(x) else {
        return Went::NotOurs;
    };
    let r = repair::plan(&m, None);
    if let Some(why) = r.names_cannot() {
        return Went::Cannot(why.to_owned());
    }
    let no_https = r.https_cannot().map(str::to_owned);
    let (Some(missing), Some(plan)) = (missing(&m, &r), r.one()) else {
        return match no_https {
            Some(why) => Went::NoHttps { why, ran: false },
            None => Went::Already,
        };
    };
    if !x.can_ask() {
        return Went::Off;
    }
    let (lines, question) = words::offer(missing, asks(&plan), x.inv);
    if x.mode.yes {
        let text = x.mode.err().block(&lines);
        let _ = write!(x.io.err, "{text}");
    } else if x.confirm(&lines, &question) != Some(true) {
        return Went::Off;
    }
    match (run(x, &m, r), no_https) {
        (Went::On(_) | Went::Already, Some(why)) => Went::NoHttps { why, ran: true },
        (went, _) => went,
    }
}

/// Who asks for the password when `plan` runs.
fn asks(plan: &Plan) -> Asks {
    let some = |s: &str| !s.trim().is_empty();
    Asks {
        password: some(&plan.script),
        before: some(&plan.as_user_before),
        after: some(&plan.as_user),
    }
}

fn run(x: &Run<'_, '_>, m: &Machine, mut r: Repair) -> Went {
    // The certificate's authority is made first, as the person, and the plan made again for it.
    if let Err(e) = r.prepare(m) {
        return Went::Failed(e.to_string(), Vec::new());
    }
    let Some(plan) = r.one() else {
        return Went::Already;
    };
    let settle = x.io.host.names_settle();
    let parts = |r: &Repair| -> Vec<String> {
        doze_doctor::heal::report(r, m, &[], true)
            .iter()
            .map(doze_doctor::heal::Item::line)
            .collect()
    };
    match x.io.host.names_plan(&plan, words::FOR_ON) {
        Ok(()) => {}
        // Root's part ran and the certificate was not trusted after it (macOS's own window closed, no screen to show
        // it at): names are on, and what is missing is said.
        Err(e) if e.after_root() => {
            let why = matches!(e, Refused::NotTrusted(_)).then(|| e.to_string());
            return match r.after_cancelled(m, settle) {
                Ok(_) if names::set_up(m) => Went::OnUntrusted(why),
                Ok(still) => Went::Failed(still.join("; "), parts(&r)),
                Err(e) => Went::Failed(e.to_string(), parts(&r)),
            };
        }
        Err(e) => return Went::Failed(e.to_string(), Vec::new()),
    }
    match r.after(m, settle) {
        Err(e) => Went::Failed(e.to_string(), parts(&r)),
        Ok(still) => match still.into_iter().next() {
            Some(why) => Went::Failed(why, parts(&r)),
            None => Went::On(parts(&r)),
        },
    }
}

/// `install --dry-run`: what would be asked, and the script a yes would run.
pub(crate) fn would(x: &Run<'_, '_>) -> Vec<String> {
    let Some(m) = machine(x) else {
        return Vec::new();
    };
    let r = repair::plan(&m, None);
    if let Some(why) = r.names_cannot() {
        return vec![String::new(), words::cannot(why)];
    }
    let no_https = r.https_cannot().map(words::no_https);
    let mut out = vec![String::new()];
    match (missing(&m, &r), r.one()) {
        (Some(missing), Some(plan)) => out.extend([words::would(missing), pasteable(&plan)]),
        _ if no_https.is_none() => out.push(words::on_already()),
        _ => {}
    }
    out.extend(no_https);
    out
}

/// Under the first `dzc`'s "set up for you": how names are turned on, when they are off. Nothing is asked.
pub(crate) fn hint(x: &Run<'_, '_>) -> Option<Line> {
    machine(x)?;
    (!x.io.host.names_here(&x.io.home).named()).then(|| words::hint(x.inv))
}

/// `doctor`'s rows: one when all is well or nothing is set up, else what is wrong, piece by piece.
pub(crate) fn rows(x: &Run<'_, '_>) -> Vec<Check> {
    let Some(m) = look(x) else {
        return Vec::new();
    };
    if m.zone_off {
        return vec![words::row_switched_off()];
    }
    if !present(&m) {
        return vec![words::row_off(x.inv)];
    }
    if let Some(home) = m.setup.serves_another() {
        return vec![Check::new(
            words::ROW,
            State::Warn,
            format!(
                "set up for another Doze home ({}): one is served at a time",
                home.display()
            ),
        )];
    }
    let mut wrong: Vec<Check> = names::checks(&m)
        .into_iter()
        .filter(|c| c.state != doze_doctor::State::Ok)
        .map(row)
        .collect();
    if m.setup.netd_state() == NetdState::Left {
        wrong.push(words::row_older());
    }
    if wrong.is_empty() {
        return vec![words::row_on(
            x.io.host.names_here(&x.io.home) == Here::Fronted,
        )];
    }
    wrong
}

/// doze-doctor's check as this program's row.
fn row(c: doze_doctor::Check) -> Check {
    let state = match c.state {
        doze_doctor::State::Ok => State::Ok,
        doze_doctor::State::Warn => State::Warn,
        doze_doctor::State::Fail => State::Fail,
        doze_doctor::State::NotChecked => State::NotChecked,
    };
    let row = Check::new(&c.name, state, c.detail);
    match c.fix {
        Some(fix) => row.fix(fix),
        None => row,
    }
}

/// The repairs that need no password, made before `doctor` looks: a row for each one tried.
pub(crate) fn unasked(x: &Run<'_, '_>) -> Vec<Check> {
    match machine(x) {
        Some(m) if m.setup.serves_another().is_none() => {
            let ask = |verb| x.io.host.names_repair(verb);
            unasked::safe(&m, &ask, x.io.host.names_settle())
                .into_iter()
                .map(row)
                .collect()
        }
        _ => Vec::new(),
    }
}

/// What `uninstall` does with the setup.
#[derive(Debug)]
pub(crate) enum Going {
    /// Nothing of it is here, or it is not this program's to look after.
    Nothing,
    /// It stays: who uses it.
    Kept(Vec<String>),
    /// Nobody else uses it.
    Goes(Box<Machine>),
}

/// Looked at before the engine goes.
pub(crate) fn going(x: &Run<'_, '_>) -> Going {
    // Switched off or not, what is on the machine is looked at.
    let Some(m) = look(x) else {
        return Going::Nothing;
    };
    if !present(&m) {
        return Going::Nothing;
    }
    let who = others::using(&m, &places(x));
    if who.is_empty() {
        Going::Goes(Box::new(m))
    } else {
        Going::Kept(who)
    }
}

impl Going {
    /// `uninstall --dry-run`'s line.
    pub(crate) fn would(&self, x: &Run<'_, '_>) -> Option<Line> {
        match self {
            Going::Nothing => None,
            Going::Kept(who) => Some(Line::of(words::kept(who))),
            Going::Goes(_) => Some(words::would_go(x.inv)),
        }
    }

    /// Takes the setup away when nobody else uses it, and says what became of it.
    pub(crate) fn go(&self, x: &mut Run<'_, '_>) -> Option<Line> {
        let m = match self {
            Going::Nothing => return None,
            Going::Kept(who) => return Some(Line::new().dim(format!("·  {}", words::kept(who)))),
            Going::Goes(m) => m,
        };
        let left = |why: Option<&str>, x: &Run<'_, '_>| {
            Some(
                Line::new()
                    .span(Tone::Warn, "!")
                    .text(format!("  {}", words::left(why, x.inv))),
            )
        };
        if !x.can_ask() {
            return left(None, x);
        }
        let plan = match m.setup.uninstall_plan() {
            Ok(plan) => plan,
            Err(e) => return left(Some(&e.to_string()), x),
        };
        let text = x.mode.err().block(&[words::going()]);
        let _ = write!(x.io.err, "{text}");
        if let Err(e) = x.io.host.names_plan(&plan, words::FOR_OFF) {
            return left(Some(&e.to_string()), x);
        }
        if m.setup.netd_state() != NetdState::Absent {
            return left(Some("its files are still there"), x);
        }
        let kept = others::forget_files(m, "dzc uninstall");
        let kept = kept.map(|words| format!("; {words}")).unwrap_or_default();
        Some(
            Line::new()
                .good("✓")
                .text(format!("  {}{kept}", words::gone())),
        )
    }
}

/// `uninstall` with no engine left: the names alone, when they are here and nobody else's.
pub(crate) fn alone(x: &mut Run<'_, '_>, going: &Going, dry_run: bool) -> Option<Outcome> {
    if !matches!(going, Going::Goes(_)) {
        return None;
    }
    let said = if dry_run { going.would(x) } else { going.go(x) }?;
    Some(Ok(crate::out::Done::ok(Changed {
        kind: "EngineInstall",
        said: vec![said],
        shown: None,
        fields: serde_json::json!({"did": "names", "dryRun": dry_run}),
    })))
}
