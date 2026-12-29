//! The doze command. The terminal is a client of doze, as the app is: most commands talk
//! to the stack's daemon, which is this same program started as one (`doze-daemon`), and start it when it is not
//! running. Where the daemon cannot run yet (Windows: it has no control socket there) those commands say so
//! (`cmd/stub.rs`); the ones that need no daemon (`version`, `lint`, `modules`, `doctor`, …) work everywhere.
//!
//! A run is [`run`] over a [`Ctx`]: everything it touches outside itself is passed in, so the tests run it in-process
//! with buffers, a temporary doze home and a registry on disk, and `main` runs it on the real process.

mod after_restart;
pub mod cli;
pub mod clock;
mod cmd;
mod complete;
mod config;
pub mod ctx;
pub mod diag;
mod diff;
pub mod exit;
pub mod fetch_child;
pub mod help;
pub use doze_fetch::http;
pub mod install;
pub use doze_fetch::lock;
mod machine;
pub mod notice;
pub mod output;
pub(crate) mod paint;
pub mod plan;
pub mod platform;
pub mod process;
pub mod project;
pub use doze_fetch::registry;
mod shared;
mod stack;
mod stream;
mod suggest;
mod table;
pub mod update;
pub mod view;

use clap::{ArgMatches, CommandFactory, FromArgMatches};
use cli::{Cli, Cmd};
pub use ctx::{Ctx, Host, Terminals, process_env};
use diag::{Diagnostic, ids};
/// The environment as doze.hcl's `env()` reads it ([`Host::env_lookup`]).
pub use doze_hcl::funcs::EnvLookup;
pub use exit::Exit;
use notice::Notices;
use output::Mode;
use std::ffi::OsString;

// fuzz:parser fuzz_argv
/// Runs one command line (`argv[0]` is the program) and says how it ended.
pub fn run(argv: Vec<OsString>, ctx: &mut Ctx<'_>) -> Exit {
    // A shell asking for completions (`COMPLETE=<shell> doze -- …`): answer it and nothing else.
    if let Some(shell) = ctx.var(complete::VAR).filter(|v| v != "0") {
        return complete::run(&shell, argv, ctx);
    }
    let asked_json = argv
        .iter()
        .take_while(|a| *a != "--")
        .any(|a| a == "--json");
    let asked_document = doze_containers_cli::asks_json(&argv);
    let root = Cli::command();
    let help = help::root(&root);
    let mut root = root.override_help(help);
    let typed = typed_path(&root, &argv);
    let parsed = root
        .try_get_matches_from_mut(argv)
        .and_then(|m| Cli::from_arg_matches(&m).map(|cli| (command_path(&m), cli)));
    let (path, cli) = match parsed {
        // `doze --version`, which other programs are asked first, is `doze version`.
        Ok((_, cli)) if cli.version => (
            "doze version".to_owned(),
            Cli {
                command: Some(Cmd::Version),
                ..cli
            },
        ),
        Ok(p) => p,
        Err(e) => return clap_error(ctx, &e, &typed, (asked_json, asked_document)),
    };
    let notices = Notices::default();
    let mode = match Mode::new(&cli.global, cli.command.as_ref(), ctx) {
        Ok(m) => m,
        Err(d) => {
            return output::finish(
                ctx,
                &Mode::fallback(ctx, asked_json),
                &path,
                Err(d),
                &notices,
            );
        }
    };
    let tell = !matches!(
        cli.command,
        Some(Cmd::Update(_) | Cmd::Completion(_) | Cmd::Refresh(_) | Cmd::Uninstall(_))
    );
    let mut notices = notices;
    let outcome = cmd::dispatch(cli.command, ctx, &mode, &mut notices);
    let exit = output::finish(ctx, &mode, &path, outcome, &notices);
    if let Some(line) = update::notice(ctx, &mode, tell) {
        let _ = writeln!(ctx.err, "{}", mode.err().dim(&line));
    }
    exit
}

/// The standalone front door of Doze Containers over this CLI's surroundings: `dzc …`, the same library
/// `doze containers …` calls, with `Invocation::dzc()`. The `dzc` program itself is doze-containers'; this is how
/// the tests here hold the two doors to the same words.
pub fn dzc(argv: Vec<OsString>, ctx: &mut Ctx<'_>) -> u8 {
    cmd::containers::dzc(argv, ctx, true)
}

/// [`dzc`] as the `dzc` program itself runs: it reaches no doze stack, so a stack's container's sleep, wake, stop and
/// start are refused with the command to type instead, never asked of the engine behind the stack's back.
pub fn dzc_alone(argv: Vec<OsString>, ctx: &mut Ctx<'_>) -> u8 {
    cmd::containers::dzc(argv, ctx, false)
}

/// `doze modules docs`, from the parsed command line (aliases come back as the command's own name).
fn command_path(m: &ArgMatches) -> String {
    let mut path = String::from("doze");
    let mut cur = m;
    while let Some((name, sub)) = cur.subcommand() {
        path.push(' ');
        path.push_str(name);
        cur = sub;
    }
    path
}

/// Help asked for prints it (exit 0); anything else clap refuses is a usage error (exit 2) in doze's own shape.
/// The commands named on a command line, as far as they are commands (`doze modules docs` for
/// `doze modules docs --wbe kafka`), for "see its --help" when the line does not parse.
fn typed_path(root: &clap::Command, argv: &[OsString]) -> String {
    let mut path = String::from("doze");
    let mut cur = root;
    for word in argv
        .iter()
        .skip(1)
        .filter_map(|a| a.to_str())
        .filter(|a| !a.starts_with('-'))
    {
        let Some(sub) = cur.find_subcommand(word) else {
            break;
        };
        path.push(' ');
        path.push_str(sub.get_name());
        cur = sub;
    }
    path
}

/// The word that is no command, when that is what is wrong.
fn wrong_word(e: &clap::Error) -> String {
    use clap::error::{ContextKind, ContextValue};
    match e.get(ContextKind::InvalidSubcommand) {
        Some(ContextValue::String(word)) => word.clone(),
        _ => String::new(),
    }
}

/// What somebody who comes from another tool means by `word` after `typed`: what does it here, and the command. The word
/// that is spelt most like it does something else (`restore` for `stop`).
fn meant(typed: &str, word: &str) -> Option<(String, String)> {
    if let Some(under) = typed.strip_prefix("doze containers") {
        let inv = doze_containers_cli::Invocation::doze();
        let e = doze_containers_cli::elsewhere(under.trim(), word, &inv)?;
        return Some((e.what, e.fix));
    }
    let (what, cmd) = match (typed, word) {
        ("doze", "stop") => (
            "doze down stops this project; doze sleep only puts it to sleep",
            "doze down",
        ),
        ("doze", "start") => ("doze up starts this project", "doze up"),
        ("doze", "rm" | "remove" | "delete") => (
            "a service goes when its block is taken out of doze.hcl; doze reset deletes the data of one, and asks first",
            "doze reset <name>",
        ),
        _ => return None,
    };
    Some((what.to_owned(), cmd.to_owned()))
}

/// The command under `typed` that `word` is a misspelling of.
fn misspelt(typed: &str, word: &str) -> Option<String> {
    let root = Cli::command();
    let mut at = &root;
    for name in typed.split(' ').skip(1) {
        at = at.find_subcommand(name)?;
    }
    let shown = at.get_subcommands().filter(|c| !c.is_hide_set());
    let names = shown.flat_map(|c| std::iter::once(c.get_name()).chain(c.get_visible_aliases()));
    let names: Vec<String> = names.map(str::to_owned).collect();
    suggest::nearest(word, &names).map(str::to_owned)
}

/// Help asked for prints it (exit 0); anything else clap refuses is a usage error (exit 2) in doze's own shape: clap's
/// first paragraph is the message, its tips are notes, and the fix is the help of the command that was typed. `document`:
/// `-o json` was asked for, which `doze containers` has.
fn clap_error(
    ctx: &mut Ctx<'_>,
    e: &clap::Error,
    typed: &str,
    (json, document): (bool, bool),
) -> Exit {
    use clap::error::ErrorKind;
    let text = e.render().to_string();
    if matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) {
        let _ = write!(ctx.out, "{}", help::without_stack_flags(&text, typed));
        return Exit::Ok;
    }
    let mut paragraphs = text
        .split("\n\n")
        .map(|p| p.lines().map(str::trim).collect::<Vec<_>>().join(" "));
    let first = paragraphs.next().unwrap_or_default();
    let mut d = Diagnostic::new(
        ids::USAGE,
        doze_display::usage_said(first.strip_prefix("error: ").unwrap_or(&first).trim()),
    );
    let word = wrong_word(e);
    let meant = meant(typed, &word);
    // Of a word that is no command the one nearest is named here: clap names several, and the best one last.
    for p in paragraphs.filter(|_| word.is_empty()) {
        for tip in doze_display::usage_tips(&p) {
            d = d.note(tip);
        }
    }
    if let Some(near) = misspelt(typed, &word).filter(|_| meant.is_none()) {
        d = d.note(format!("did you mean `{typed} {near}`?"));
    }
    d = match meant {
        Some((what, cmd)) => d.note(what).fix(cmd),
        None => d.fix(format!("{typed} --help")),
    };
    if document && typed.starts_with("doze containers") {
        let _ = writeln!(ctx.err, "{}", cmd::containers::document(&d));
        return Exit::Usage;
    }
    output::finish(
        ctx,
        &Mode::fallback(ctx, json),
        typed,
        Err(d),
        &Notices::default(),
    )
}

/// The words [`process::main`] takes before the command line is parsed, which no person types: the network daemon
/// dns-setup installs, its repair helper (launchd starts both as a copy of the program that ran setup) and the word that
/// asks it, the stack's daemon (`ctl::start` runs `<this program> __daemon`) and the daemon's download child
/// (`__fetch`), and what the login item runs (`__after-restart`). Every word [`process::main`] takes is here: one left out is an unknown flag to the app. A program that embeds the CLI runs them through [`process::main`] and so hosts its own daemon.
pub const HIDDEN_WORDS: &[&str] = &[
    doze_names::HELPER_ARG,
    doze_names::fixd::ARG,
    doze_names::fixd_client::ASK_ARG,
    doze_daemon::ctl::ARG,
    doze_daemon::container::ARG,
    fetch_child::ARG,
    after_restart::ARG,
];

/// Whether `word` names a doze command (or one of its aliases, hidden ones included, and [`HIDDEN_WORDS`]): what a
/// program that carries the CLI beside its own face (the desktop app) checks to hand a command line to
/// [`process::main`].
pub fn is_command(word: &str) -> bool {
    matches!(word, "help" | "--version" | "-V")
        || HIDDEN_WORDS.contains(&word)
        || Cli::command().find_subcommand(word).is_some()
}
