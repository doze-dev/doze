//! The output contract, for people, scripts and agents (as the Go doze published it):
//!
//! - stdout carries what a command produced; stderr carries progress, notices and errors.
//! - `--json` (or `DOZE_JSON=1`) makes stdout one envelope, `doze/v1`, on success and on failure alike, for every
//!   command that has a result to give; a command without one refuses `--json`.
//! - `-q` prints nothing on stdout: the exit code is the answer.
//! - colour only on a terminal, never under `NO_COLOR` or `--no-color`.
//!
//! The update line, at most once a day on an interactive terminal, comes last ([`crate::update`]).

use crate::cli::{Cmd, Global};
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::exit::Exit;
use crate::notice::Notices;
use crate::paint::Paint;
use crate::view::View;
use serde::Serialize;
use std::path::PathBuf;
use std::time::Duration;

/// How this run prints, from the global flags and the environment.
#[derive(Debug, Clone)]
pub struct Mode {
    pub json: bool,
    pub quiet: bool,
    pub color_out: bool,
    pub color_err: bool,
    /// `--no-color`, as it was given (a command that paints for itself, `doze containers`, is told).
    pub no_color: bool,
    pub yes: bool,
    pub timeout: Duration,
    /// Which config: `-c`'s path, or with `--shared` the shared stack's folder.
    pub config: Option<PathBuf>,
    /// `--shared` named it, not `-c`.
    pub shared: bool,
    /// `--var name=value`, the last of a name winning (as Go's map).
    pub vars: std::collections::BTreeMap<String, String>,
}

impl Mode {
    /// Before the command line is understood (a usage error): plain, JSON only if asked for in so many words.
    pub(crate) fn fallback(ctx: &Ctx<'_>, json: bool) -> Mode {
        Mode {
            json,
            quiet: false,
            color_out: false,
            color_err: color(ctx, ctx.term.stderr, false),
            no_color: false,
            yes: false,
            timeout: Duration::from_secs(300),
            config: None,
            shared: false,
            vars: std::collections::BTreeMap::new(),
        }
    }

    pub(crate) fn new(g: &Global, cmd: Option<&Cmd>, ctx: &Ctx<'_>) -> Result<Mode, Diagnostic> {
        let capable = json_capable(cmd);
        let json = g.json || (!g.quiet && capable && ctx.var("DOZE_JSON").as_deref() == Some("1"));
        let mode = Mode {
            json,
            quiet: g.quiet,
            color_out: color(ctx, ctx.term.stdout, g.no_color),
            color_err: color(ctx, ctx.term.stderr, g.no_color),
            no_color: g.no_color,
            yes: g.yes || ctx.var("DOZE_YES").as_deref() == Some("1"),
            timeout: g.timeout,
            config: crate::shared::config_of(g, &ctx.home)?,
            shared: g.shared,
            vars: g.vars.iter().cloned().collect(),
        };
        if g.json && g.quiet {
            return Err(Diagnostic::new(
                ids::JSON_AND_QUIET,
                "--json and -q ask for opposite things",
            )
            .fix("pick one: --json for a program, -q for the exit code alone"));
        }
        if g.json && matches!(cmd, Some(Cmd::Containers(_))) {
            // The frozen v1 envelope stays with the commands it was published for; new commands speak v2 only.
            return Err(Diagnostic::new(
                ids::NO_JSON,
                "doze containers prints the doze/v2 contract, not the --json (doze/v1) envelope",
            )
            .fix("use -o json"));
        }
        if g.json && !capable {
            return Err(
                Diagnostic::new(ids::NO_JSON, "this command has no JSON result").fix("drop --json"),
            );
        }
        Ok(mode)
    }

    /// The flag that named [`Mode::config`], as a refusal of it says.
    pub(crate) fn config_flag(&self) -> &'static str {
        if self.shared { "--shared" } else { "-c" }
    }

    pub(crate) fn out(&self) -> Paint {
        Paint::new(self.color_out)
    }

    pub(crate) fn err(&self) -> Paint {
        Paint::new(self.color_err)
    }
}

fn color(ctx: &Ctx<'_>, terminal: bool, no_color: bool) -> bool {
    terminal
        && !no_color
        && ctx.var("NO_COLOR").is_none()
        && ctx.var("TERM").as_deref() != Some("dumb")
}

/// Commands with a result to give as JSON: all but those that hand the terminal to something else or print a script.
/// `open --console` has one: the console's address, and whether it was opened.
pub(crate) fn json_capable(cmd: Option<&Cmd>) -> bool {
    if let Some(Cmd::Open(o)) = cmd {
        return o.console.is_some();
    }
    !matches!(
        cmd,
        None | Some(
            Cmd::Run(_)
                | Cmd::Connect(_)
                | Cmd::Completion(_)
                | Cmd::Refresh(_)
                | Cmd::Containers(_)
                | Cmd::Engine(_)
        )
    )
}

/// What a command produced: its result, and what kept it from being the whole answer (a partial check, a failure
/// found) when something did.
#[derive(Debug)]
pub struct Done {
    pub view: View,
    pub problem: Option<Diagnostic>,
}

impl Done {
    pub(crate) fn ok(view: View) -> Done {
        Done {
            view,
            problem: None,
        }
    }
}

/// A command's outcome: a result (perhaps with a problem), or only a problem.
pub type Outcome = Result<Done, Diagnostic>;

#[derive(Serialize)]
struct Envelope<'a> {
    schema: &'static str,
    command: &'a str,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    warnings: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<crate::diag::ErrorBody<'a>>,
}

/// Prints the outcome as the mode says and gives the exit class. Write errors are ignored: a reader that went away
/// (`| head`) is not a failure of the command.
pub(crate) fn finish(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    command: &str,
    outcome: Outcome,
    notices: &Notices,
) -> Exit {
    let (view, problem) = match outcome {
        Ok(d) => (Some(d.view), d.problem),
        Err(d) => (None, Some(d)),
    };
    if let Some(View::Exited(code)) = view {
        // The command printed its own result and errors; only its exit code is left to give.
        let _ = ctx.out.flush();
        return if code == 0 {
            Exit::Ok
        } else {
            Exit::Child(code)
        };
    }
    let exit = problem.as_ref().map_or(Exit::Ok, Diagnostic::exit);
    if mode.json {
        // A stream wrote its own lines and its end line; nothing follows it.
        if matches!(view, Some(View::Streamed)) {
            return exit;
        }
        let env = Envelope {
            schema: "doze/v1",
            command,
            ok: exit == Exit::Ok,
            // Keys sorted: serde_json's `preserve_order` is a workspace-wide feature (another crate turns it on), so
            // without this the order of a `data` object would depend on what else was built alongside the CLI.
            data: view.as_ref().filter(|v| !v.is_empty()).map(|v| {
                let mut data = serde_json::to_value(v).unwrap_or(serde_json::Value::Null);
                data.sort_all_objects();
                data
            }),
            warnings: notices.lines(),
            error: problem.as_ref().map(Diagnostic::json),
        };
        let text = doze_control::go_pretty(&env).unwrap_or_default();
        let _ = writeln!(ctx.out, "{text}");
        return exit;
    }
    if let Some(v) = &view
        && !mode.quiet
    {
        let _ = write!(ctx.out, "{}", v.human(mode.out()));
    }
    // The result first, then what is said about it: stdout is buffered, stderr is not.
    let _ = ctx.out.flush();
    if let Some(d) = &problem {
        let _ = write!(ctx.err, "{}", d.render(mode.err()));
    }
    for n in notices.lines() {
        let _ = writeln!(ctx.err, "{} {n}", mode.err().warn("!"));
    }
    exit
}
