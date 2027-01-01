//! One file per command that is built; the rest answer from [`stub`]. Dispatch is one exhaustive match, so a command
//! added to the surface cannot go unanswered.

mod accepts;
mod add;
pub(crate) mod ask;
pub(crate) mod backup;
pub(crate) mod bug;
pub(crate) mod clashes;
pub(crate) mod connect;
pub(crate) mod console;
pub(crate) mod containers;
pub(crate) mod crashed;
mod crossed;
pub(crate) mod decl;
pub(crate) mod declared;
pub(crate) mod docs;
mod docs_view;
pub(crate) mod doctor;
pub(crate) mod down;
pub(crate) mod drift;
mod dry;
pub(crate) mod env;
pub(crate) mod fetch;
pub(crate) mod first_start;
pub(crate) mod first_start_waits;
pub(crate) mod folder_away;
pub(crate) mod format;
mod graph;
mod handover;
mod heal;
mod image;
pub(crate) mod init;
mod let_go;
pub(crate) mod lint;
pub(crate) mod logs;
pub(crate) mod modules;
pub(crate) mod moved_folder;
pub(crate) mod moving;
pub(crate) mod names_off;
pub(crate) mod no_volume;
pub(crate) mod nowhere;
pub(crate) mod old_name;
pub(crate) mod open;
pub(crate) mod outputs;
mod pin;
mod progress;
mod ready;
mod remember;
pub(crate) mod repair;
pub(crate) mod report;
mod reread;
mod reset;
pub(crate) mod restore;
mod run;
mod runs_on;
pub(crate) mod settings;
pub(crate) mod setup;
mod shares;
mod stack_line;
pub(crate) mod status;
pub(crate) mod stopped;
pub(crate) mod stub;
mod sync;
pub(crate) mod taken_data;
pub(crate) mod task;
mod this_terminal;
mod told;
mod trust;
mod trust_hint;
mod trust_settle;
mod turned_off;
mod twin;
mod unapplied;
pub(crate) mod unfinished;
pub(crate) mod uninstall;
pub(crate) mod up;
pub(crate) mod update;
pub(crate) mod upgrade;
mod verbs;
pub(crate) mod verify;
pub(crate) mod version;
mod watch;
pub(crate) mod why;

use crate::cli::Cmd;
use crate::cli::setup::ModulesCmd;
use crate::ctx::Ctx;
use crate::notice::Notices;
use crate::output::{Done, Mode, Outcome};
use crate::view::View;

/// Runs `cmd`.
pub(crate) fn dispatch(
    cmd: Option<Cmd>,
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    notices: &mut Notices,
) -> Outcome {
    let Some(cmd) = cmd else {
        return open::bare(ctx, mode, notices);
    };
    match cmd {
        Cmd::Containers(c) => Ok(containers::run(ctx, mode, &c)),
        Cmd::Engine(w) => containers::engine_word(&w),
        Cmd::Version => version::run(),
        Cmd::Settings(s) => settings::run(ctx, &s, notices),
        Cmd::Completion(c) => Ok(Done::ok(View::Raw(crate::complete::registration(c.shell)))),
        Cmd::Doctor(d) if d.dry_run && !d.fix && !d.print_fix => Err(crate::diag::Diagnostic::new(
            crate::diag::ids::USAGE,
            "--dry-run goes with --fix: doctor itself changes nothing",
        )
        .fix("doze doctor --fix --dry-run")),
        Cmd::Doctor(d) if d.fix || d.print_fix => setup::fix(ctx, mode, d.dry_run || d.print_fix),
        Cmd::Doctor(d) => doctor::run(ctx, mode, d.verbose, !d.look),
        Cmd::DnsSetup(a) => setup::dns_setup(ctx, &a),
        Cmd::Trust(a) => trust::run_trust(ctx, mode, &a),
        Cmd::Update(u) => update::run(ctx, u.dry_run),
        Cmd::Uninstall(u) => uninstall::run(ctx, mode, &u),
        Cmd::Refresh(r) => update::refresh(ctx, &r),
        Cmd::Status(s) => status::run(ctx, mode, &s, notices),
        Cmd::Wake(n) => crossed::by_a_stop(ctx, mode, |ctx| verbs::wake(ctx, mode, &n)),
        Cmd::Sleep(n) => crossed::by_a_stop(ctx, mode, |ctx| verbs::sleep(ctx, mode, &n)),
        Cmd::Restart(n) => crossed::by_a_stop(ctx, mode, |ctx| verbs::restart(ctx, mode, &n)),
        Cmd::Reset(n) => reset::reset(ctx, mode, &n),
        Cmd::Backup(b) => backup::run(ctx, mode, &b),
        Cmd::Restore(r) => restore::run(ctx, mode, &r, notices),
        Cmd::Off(n) => crossed::by_a_stop(ctx, mode, |ctx| verbs::on_off(ctx, mode, &n, true)),
        Cmd::On(n) => crossed::by_a_stop(ctx, mode, |ctx| verbs::on_off(ctx, mode, &n, false)),
        Cmd::Pin(p) => crossed::by_a_stop(ctx, mode, |ctx| pin::run(ctx, mode, &p)),
        Cmd::Task(t) => crossed::by_a_stop(ctx, mode, |ctx| task::run(ctx, mode, &t)),
        Cmd::Logs(l) => logs::run(ctx, mode, &l),
        Cmd::Why(w) => why::run(ctx, mode, &w, notices),
        Cmd::Lint(l) => lint::run(ctx, mode, &l),
        Cmd::Fmt(f) => format::run(ctx, mode, &f),
        Cmd::Add(a) => add::run(&a),
        Cmd::Init(i) => init::run(ctx, mode, &i),
        Cmd::Bug => bug::run(ctx, mode),
        Cmd::Down(d) => down::run(ctx, mode, &d, notices),
        Cmd::Up(u) => up::run(ctx, mode, &u, notices),
        Cmd::Run(r) => run::run(ctx, mode, &r),
        Cmd::Env(e) => env::run(ctx, mode, &e),
        Cmd::Output(o) => outputs::run(ctx, mode, &o),
        Cmd::Url(u) => env::url(ctx, mode, &u),
        Cmd::Sync(s) => sync::run(ctx, mode, &s),
        Cmd::Connect(c) => connect::run(ctx, mode, &c),
        Cmd::Open(o) => open::run(ctx, mode, &o, notices),
        Cmd::Modules(m) => match m.command {
            None => modules::run(ctx, mode),
            Some(ModulesCmd::Docs(d)) => docs::run(ctx, mode, &d, notices),
            Some(ModulesCmd::Verify) => verify::run(ctx, mode),
            Some(ModulesCmd::Upgrade(u)) => upgrade::run(ctx, mode, &u),
        },
    }
}
