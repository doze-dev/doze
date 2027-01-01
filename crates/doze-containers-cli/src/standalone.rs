//! The standalone front door: a whole command line (`dzc status -w`) parsed here, with the flags the doze CLI has
//! of its own (`-y`, `-q`, `--no-color`). A wrong command line is a usage error in the same shape as every other
//! refusal (exit 2); `--help` at the root is the one screen of board 17.

use crate::args::Containers;
use crate::out::{self, Mode};
use crate::{Globals, Invocation, Io};
use clap::{CommandFactory, FromArgMatches, Parser};
use doze_containers_view::elsewhere::elsewhere;
use doze_containers_view::problem::{Problem, codes};
use std::ffi::OsString;

#[derive(Debug, Parser)]
#[command(
    name = "dzc",
    about = "A container engine that sleeps when idle.",
    disable_help_subcommand = true
)]
struct Standalone {
    #[command(flatten)]
    containers: Containers,
    /// Answer yes to a question (never to a word that must be typed)
    #[arg(short = 'y', long, global = true)]
    yes: bool,
    /// Print nothing on stdout: the exit code is the answer (of containers, images and volumes: their ids)
    #[arg(short, long, global = true)]
    quiet: bool,
    /// No colour, even on a terminal
    #[arg(long, global = true)]
    no_color: bool,
    /// Print the version
    #[arg(short = 'V', long)]
    version: bool,
}

/// The standalone command as `clap` sees it, for its help and for completions.
#[must_use]
pub fn command(inv: &Invocation) -> clap::Command {
    Standalone::command()
        .name(inv.program())
        .bin_name(inv.program())
        .override_help(crate::help(inv))
}

/// The commands named on a command line, as far as they are commands (`dzc status` for `dzc status --wat`), for
/// "see its --help" when the line does not parse.
fn typed_path(root: &clap::Command, argv: &[OsString], inv: &Invocation) -> String {
    let word = argv
        .iter()
        .skip(1)
        .filter_map(|a| a.to_str())
        .find(|a| !a.starts_with('-'))
        .and_then(|w| root.find_subcommand(w));
    match word {
        Some(sub) => inv.cmd(sub.get_name()),
        None => inv.program().to_owned(),
    }
}

/// Help asked for prints it (exit 0); anything else clap refuses is a usage error (exit 2): clap's first paragraph
/// is the message, its tips are notes, and the fix is the help of the command that was typed.
fn clap_error(
    io: &mut Io<'_>,
    e: &clap::Error,
    (typed, json): (&str, bool),
    inv: &Invocation,
) -> u8 {
    use clap::error::ErrorKind;
    let text = e.render().to_string();
    if matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) {
        let _ = write!(io.out, "{text}");
        return 0;
    }
    let mut paragraphs = text
        .split("\n\n")
        .map(|p| p.lines().map(str::trim).collect::<Vec<_>>().join(" "));
    let first = paragraphs.next().unwrap_or_default();
    let mut d = Problem::new(
        codes::USAGE,
        doze_containers_view::usage_said(first.strip_prefix("error: ").unwrap_or(&first).trim()),
    );
    let word = match e.get(clap::error::ContextKind::InvalidSubcommand) {
        Some(clap::error::ContextValue::String(w)) => w.as_str(),
        _ => "",
    };
    let under = typed.strip_prefix(inv.program()).unwrap_or_default();
    let elsewhere = elsewhere(under.trim(), word, inv);
    // The word that is spelt most like one of Docker's does something else.
    for p in paragraphs.filter(|_| elsewhere.is_none()) {
        for tip in doze_containers_view::usage_tips(&p) {
            d = d.note(tip);
        }
    }
    let d = match elsewhere {
        Some(e) => d.note(e.what).fix(e.fix),
        None => d.fix(format!("{typed} --help")),
    };
    let output = json.then_some(crate::args::Output::Json);
    let mode = Mode::new(output, &Globals::default(), io);
    out::finish(io, &mode, Err(d))
}

/// `-o json` stands in a command line that could not be read, so what is wrong with it is said as a document.
#[must_use]
pub fn asks_json(argv: &[OsString]) -> bool {
    let words: Vec<_> = argv
        .iter()
        .take_while(|a| *a != "--")
        .map(|a| a.to_string_lossy())
        .collect();
    let two = |w: &[std::borrow::Cow<'_, str>]| matches!(w, [o, v] if (o == "-o" || o == "--output") && v == "json");
    words.windows(2).any(two)
        || words
            .iter()
            .any(|w| matches!(w.as_ref(), "-ojson" | "-o=json" | "--output=json"))
}

/// A refusal before any command is read (no home to find the engine under), said as every refusal is.
pub(crate) fn refuse(io: &mut Io<'_>, problem: Problem) -> u8 {
    let mode = Mode::new(None, &Globals::default(), io);
    out::finish(io, &mode, Err(problem))
}

/// Runs one whole command line (`argv[0]` is the program) and gives the process exit code.
pub fn main(argv: Vec<OsString>, inv: &Invocation, io: &mut Io<'_>) -> u8 {
    let mut root = command(inv);
    let typed = typed_path(&root, &argv, inv);
    let json = asks_json(&argv);
    let parsed = root
        .try_get_matches_from_mut(argv)
        .and_then(|m| Standalone::from_arg_matches(&m));
    let cli = match parsed {
        Ok(c) => c,
        Err(e) => return clap_error(io, &e, (&typed, json), inv),
    };
    if cli.version {
        let _ = writeln!(io.out, "{} {}", inv.program(), io.version);
        return 0;
    }
    let globals = Globals {
        yes: cli.yes,
        quiet: cli.quiet,
        no_color: cli.no_color,
    };
    crate::run(&cli.containers, &globals, inv, io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Host, Terminals};

    struct NoMachine;
    impl Host for NoMachine {
        fn var(&self, _name: &str) -> Option<String> {
            None
        }
    }

    fn dzc(args: &[&str]) -> (u8, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut io = Io {
            host: &NoMachine,
            out: &mut out,
            err: &mut err,
            term: Terminals::default(),
            home: std::env::temp_dir().join("dzc-no-such-home"),
            version: "0.1.0",
        };
        let argv = std::iter::once("dzc")
            .chain(args.iter().copied())
            .map(Into::into)
            .collect();
        let code = main(argv, &Invocation::dzc(), &mut io);
        (
            code,
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
        )
    }

    /// `ls` and `list` are `ps`: the same refusal with no engine, never "there is no command".
    #[test]
    fn ls_and_list_are_the_list() {
        let (_, _, ps) = dzc(&["ps"]);
        for word in ["ls", "list"] {
            let (code, out, err) = dzc(&[word]);
            assert_ne!(code, 0, "{out}");
            assert!(!err.contains("there is no command"), "{err}");
            assert_eq!(err, ps, "{word}");
        }
    }

    /// Board cli-17 through the standalone door: the root help is the one screen, in `dzc`'s own name.
    #[test]
    fn the_root_help_is_the_one_screen() {
        let (code, out, err) = dzc(&["--help"]);
        assert_eq!((code, err.as_str()), (0, ""));
        assert_eq!(out, crate::help(&Invocation::dzc()));
        assert!(out.contains("  dzc                        the list (-a includes stopped)\n"));
        assert!(out.contains("  dzc top                    the live view (full screen)\n"));
        for word in ["off", "on", "reset"] {
            assert!(
                !out.contains(&format!("{word} ·")),
                "{word} is only doze's: {out}"
            );
        }
        // A container's sleep is told from a stop, and from the engine's sleep (no name).
        let (code, out, _) = dzc(&["sleep", "--help"]);
        assert_eq!(code, 0);
        assert!(
            out.contains("Usage: dzc sleep [OPTIONS] [container]..."),
            "{out}"
        );
        assert!(
            out.contains("wakes on its next connection (a stopped one stays off)"),
            "{out}"
        );
        let (code, out, _) = dzc(&["--version"]);
        assert_eq!((code, out.as_str()), (0, "dzc 0.1.0\n"));
    }

    // On Windows every command answers that the engine runs inside WSL, before its own refusals.
    #[cfg(unix)]
    #[test]
    fn a_wrong_command_line_is_a_usage_error_naming_the_help_to_read() {
        let (code, out, err) = dzc(&["status", "--wat"]);
        assert_eq!((code, out.as_str()), (2, ""));
        assert!(
            err.starts_with("error[DZ0101]: `--wat` is not something this command takes"),
            "{err}"
        );
        assert!(err.ends_with("  fix: dzc status --help\n"), "{err}");
        for json in [&["-o", "json"][..], &["--output=json"], &["-ojson"]] {
            let (code, _, err) = dzc(&[&["ps", "--al"], json].concat());
            let said: serde_json::Value = serde_json::from_str(&err).expect(&err);
            let error = &said["error"];
            assert_eq!((code, &error["exit"]), (2, &2.into()));
            assert_eq!(error["notes"][0], "did you mean `--all`?");
        }
        let (code, _, err) = dzc(&["frobnicate"]);
        assert_eq!(code, 2);
        assert!(err.ends_with("  fix: dzc --help\n"), "{err}");
        // The live view takes a terminal: piped, it refuses before it looks for an engine, naming what works there.
        let (code, out, err) = dzc(&["top"]);
        assert_eq!((code, out.as_str()), (2, ""));
        assert_eq!(
            err,
            "error[DZ0101]: the live view needs a terminal: it draws the whole screen and reads keys\n  fix: dzc status -w   (the engine, redrawn as it changes; -o json for a program)\n"
        );
        let (code, _, err) = dzc(&["-a", "status"]);
        assert_eq!(code, 2);
        assert!(
            err.contains("-a goes with the list, not with `status`") && err.contains("fix: dzc -a")
        );
        let (code, _, err) = dzc(&["status", "-o", "json", "-q"]);
        assert_eq!(code, 2);
        assert!(
            err.starts_with("error[DZ0102]: -o json and -q ask for opposite things"),
            "{err}"
        );
    }
}
