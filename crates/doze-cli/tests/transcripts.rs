//! Transcript tests: each file in tests/transcripts/ is a scenario (a sandbox set up by `@` lines, then commands) and
//! what doze printed for each command, three times over: plain (a pipe), as JSON (`--json`), and as a person at a
//! terminal sees it (`@ tty` files; colour drawn as ⟨…⟩). Plain and JSON are the stable contracts of rule 6.
//! `DOZE_BLESS=1 cargo test -p doze-cli --test transcripts` rewrites the files from what doze prints now.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
#[path = "support/setup.rs"]
mod setup;

use doze_cli::Terminals;
use fixture::Sandbox;
use std::fmt::Write as _;
use std::path::Path;

/// One scenario file.
struct Scenario {
    head: Vec<String>,
    setup: Vec<String>,
    commands: Vec<String>,
}

fn parse(text: &str) -> Scenario {
    let mut s = Scenario {
        head: vec![],
        setup: vec![],
        commands: vec![],
    };
    for line in text.lines() {
        if let Some(c) = line.strip_prefix("$ doze") {
            s.commands.push(c.trim().to_string());
        } else if let Some(d) = line.strip_prefix("@ ") {
            s.setup.push(d.to_string());
        } else if line.starts_with('#') && s.commands.is_empty() {
            s.head.push(line.to_string());
        }
    }
    s
}

fn has(s: &Scenario, d: &str) -> bool {
    s.setup.iter().any(|x| x == d)
}

/// Every form of the sandbox a person could see, as `{sandbox}`: as given, as the system resolves it (`canon`: on
/// Windows a verbatim `\\?\C:\…` path, with 8.3 short names spelled out), that resolved path as doze shows it (no
/// verbatim prefix, `doze_os::fs::shown`), and each of those with its backslashes doubled, as JSON writes them.
/// Longest first, so a form that holds another is replaced whole.
fn sandboxed(text: &str, root: &str, canon: &str) -> String {
    let mut forms: Vec<String> = Vec::new();
    for f in [
        canon.to_owned(),
        doze_os::fs::shown_text(canon),
        root.to_owned(),
    ] {
        for g in [f.replace('\\', "\\\\"), f] {
            if !g.is_empty() && !forms.contains(&g) {
                forms.push(g);
            }
        }
    }
    forms.sort_by_key(|f| std::cmp::Reverse(f.len()));
    forms
        .iter()
        .fold(text.to_owned(), |t, f| t.replace(f.as_str(), "{sandbox}"))
}

/// The sandbox in every form doze can print it is `{sandbox}`, on every system: a Windows sandbox whose resolved path
/// is verbatim and long-named (`\\?\C:\Users\runneradmin\…`) while the given one is short-named (`RUNNER~1`).
#[test]
fn every_form_of_the_sandbox_is_one_word() {
    let root = r"C:\Users\RUNNER~1\AppData\Local\Temp\dz-t-1-0";
    let canon = r"\\?\C:\Users\runneradmin\AppData\Local\Temp\dz-t-1-0";
    let shown = r"C:\Users\runneradmin\AppData\Local\Temp\dz-t-1-0";
    for (text, want) in [
        (
            format!("  ✓  home  {shown}\\home"),
            r"  ✓  home  {sandbox}\home".to_owned(),
        ),
        (format!("{canon}\\home"), r"{sandbox}\home".to_owned()),
        (format!("{root}\\home"), r"{sandbox}\home".to_owned()),
        (
            format!("\"detail\": \"{}\\\\home\"", shown.replace('\\', "\\\\")),
            r#""detail": "{sandbox}\\home""#.to_owned(),
        ),
    ] {
        assert_eq!(sandboxed(&text, root, canon), want, "{text}");
    }
    assert_eq!(
        sandboxed("/private/tmp/x/home", "/tmp/x", "/private/tmp/x"),
        "{sandbox}/home"
    );
}

/// Paths, platform and timing that differ between machines, made the same.
fn normalize(text: &str, sb: &Sandbox) -> String {
    let root = sb.root.display().to_string();
    let os_arch = doze_cli::platform::os_arch();
    let (os, arch) = os_arch.split_once('/').unwrap();
    // The sandbox as the system resolves it too (/tmp is /private/tmp on a Mac).
    let canon = sb
        .root
        .canonicalize()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| root.clone());
    let mut t = sandboxed(text, &root, &canon)
        .replace(&doze_cli::platform::triple(), "{triple}")
        .replace(&os_arch, "{os}/{arch}")
        .replace(&format!("\"os\": \"{os}\""), "\"os\": \"{os}\"")
        .replace(&format!("\"arch\": \"{arch}\""), "\"arch\": \"{arch}\"")
        .replace(&docker_hint(), "{docker-install}")
        .replace(" s on this machine", " s on this Mac")
        .replace("not installed on this machine", "not installed on this Mac")
        .replace("every tool on this machine", "every tool on this Mac")
        // A Mac says where the engine's program comes from (it has no install command): one text for both.
        .replace(MAC_PROGRAM, "")
        .replace(LINUX_HAS_NO_VM, "")
        .replace("\x1b[", "⟨")
        .replace('\r', "⟨cr⟩");
    // Windows paths under the sandbox read as Unix ones.
    t = t
        .lines()
        .map(|l| {
            if l.contains("{sandbox}") {
                l.replace("\\\\", "/").replace('\\', "/")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let t: String = t
        .lines()
        .map(
            |l| match l.trim_start().strip_prefix("\"cached_seconds_ago\": ") {
                Some(rest) => l.replace(rest.trim_end_matches(','), "{n}"),
                None => l.to_string(),
            },
        )
        .collect::<Vec<_>>()
        .join("\n");
    let t = no_engine(&measured(&t));
    if text.ends_with('\n') { t + "\n" } else { t }
}

/// How an engine that does not answer is started differs by system (Linux installs it; a Mac starts the daemon by
/// hand, from a path of this machine): its notes and fix read as one fix, `{how the engine is started here}`, so one
/// text serves both (doze-containers-view's tests hold each system's words).
fn no_engine(t: &str) -> String {
    const SAID: &str = "  fix: {how the engine is started here}";
    let mut out: Vec<&str> = Vec::new();
    let mut lines = t.lines().peekable();
    while let Some(l) = lines.next() {
        let body = l.strip_prefix("  ").unwrap_or("");
        if body == "the engine is not installed on this Mac, or not activated for this Doze home"
            && lines.peek().is_some_and(|n| n.ends_with(" install"))
        {
            lines.next();
            out.push(SAID);
        } else if body == "the engine is not running for this Doze home" {
            while lines.peek().is_some_and(|n| n.starts_with("  ")) {
                lines.next();
            }
            out.push(SAID);
        } else {
            out.push(l);
        }
    }
    out.join("\n")
}

/// What doctor measured or was handed by the system, said the same on every run: how long the pull took, the free
/// port, the length of the socket's path.
fn measured(t: &str) -> String {
    t.lines()
        .map(|l| {
            let l = match l.split_once(" from Docker Hub in ") {
                Some((head, _)) => format!("{head} from Docker Hub in {{time}}"),
                None => l.to_owned(),
            };
            // The socket's path is as long as the sandbox's: its length is said as {n}.
            let l = match l.split_once(" characters (the limit is ") {
                Some((head, rest)) => format!(
                    "{}{{n}} characters (the limit is {rest}",
                    head.trim_end_matches(|c: char| c.is_ascii_digit())
                ),
                None => l,
            };
            match l
                .split_once("127.0.0.1:")
                .filter(|_| l.contains("published port"))
            {
                Some((head, rest)) => format!(
                    "{head}127.0.0.1:{{port}}{}",
                    rest.trim_start_matches(|c: char| c.is_ascii_digit())
                ),
                None => l,
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// What an empty list adds on Linux, where there is no VM to say asleep or awake of: left out, so one text serves
/// every system (doze-containers-view's tests hold both).
const LINUX_HAS_NO_VM: &str = " (Linux runs containers directly: no VM, nothing to wake)";

/// What a Mac adds to the doctor's row when the engine's program is not beside the CLI.
const MAC_PROGRAM: &str =
    "; the program comes in doze-containers' download (Homebrew, the tarball) or in Doze.app";

/// The line that installs a docker CLI on this system (no os-release in the sandbox), which transcripts say as
/// `{docker-install}`.
fn docker_hint() -> String {
    if cfg!(target_os = "macos") {
        "brew install docker".to_owned()
    } else {
        "install your distribution's docker CLI package (often docker-cli)".to_owned()
    }
}

/// `@ untimed`: what the CLI timed with its own stopwatch (a task's run, "✓ migrate done in 1ms") said without the
/// time, which differs run to run. The daemon's numbers (from its journal) are the fixture's and stay.
fn untime(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<String> = Vec::new();
    let field = |l: &str| l.trim_start_matches("| ").trim_start().to_owned();
    for (i, l) in lines.iter().enumerate() {
        // A verb's result (`"state"` then `"took_ms"`), not a recorded run read back from a file.
        let after_state = out
            .last()
            .is_some_and(|p| field(p).starts_with("\"state\":"));
        if after_state && field(l).starts_with("\"took_ms\":") {
            let closes = lines.get(i + 1).is_some_and(|n| {
                n.trim_start_matches("| ")
                    .trim_start()
                    .starts_with(['}', ']'])
            });
            if let (true, Some(last)) = (closes, out.last_mut()) {
                *last = last.trim_end_matches(',').to_owned();
            }
            continue;
        }
        match l
            .strip_prefix("| ✓ ")
            .and_then(|rest| rest.rsplit_once(" in "))
        {
            Some((head, _)) => out.push(format!("| ✓ {head}")),
            None => out.push((*l).to_owned()),
        }
    }
    let mut t = out.join("\n");
    if text.ends_with('\n') {
        t.push('\n');
    }
    t
}

fn section(out: &mut String, title: &str, body: &str) {
    if body.is_empty() {
        return;
    }
    let _ = writeln!(out, "{title}:");
    for l in body.lines() {
        let _ = writeln!(out, "| {l}");
    }
}

/// Runs every command of a scenario the three ways and writes the transcript.
fn transcript(s: &Scenario) -> String {
    let mut out = s.head.join("\n");
    out.push('\n');
    for d in &s.setup {
        let _ = writeln!(out, "@ {d}");
    }
    let tty = has(s, "tty");
    let modes: Vec<(&str, Terminals, bool)> = [
        Some(("", Terminals::default(), false)),
        (!has(s, "no-json")).then_some(("json ", Terminals::default(), true)),
        tty.then_some((
            "tty ",
            Terminals {
                stdin: true,
                stdout: true,
                stderr: true,
            },
            false,
        )),
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut results: Vec<Vec<String>> = vec![Vec::new(); s.commands.len()];
    for (label, term, json) in modes {
        let (sb, host, _daemon) = setup::prepare(&s.setup);
        for (i, c) in s.commands.iter().enumerate() {
            let mut args: Vec<&str> = c.split_whitespace().collect();
            if json && !args.contains(&"--json") {
                args.push("--json");
            }
            let ran = fixture::run(&sb, &host, term, has(s, "registry"), &args);
            let mut r = String::new();
            let _ = writeln!(r, "{label}exit {}", ran.code);
            if json {
                section(&mut r, "json", &normalize(&ran.stdout, &sb));
                section(&mut r, "json stderr", &normalize(&ran.stderr, &sb));
            } else {
                section(
                    &mut r,
                    &format!("{label}stdout"),
                    &normalize(&ran.stdout, &sb),
                );
                section(
                    &mut r,
                    &format!("{label}stderr"),
                    &normalize(&ran.stderr, &sb),
                );
                let spawned: Vec<String> = host
                    .spawned
                    .borrow_mut()
                    .drain(..)
                    .map(|a| a.join(" "))
                    .collect();
                section(
                    &mut r,
                    &format!("{label}spawned"),
                    &normalize(&spawned.join("\n"), &sb),
                );
                let opened: Vec<String> = host.opened.borrow_mut().drain(..).collect();
                section(&mut r, &format!("{label}opened"), &opened.join("\n"));
            }
            results[i].push(r);
        }
    }
    for (c, r) in s.commands.iter().zip(results) {
        let _ = writeln!(out, "\n$ {}", format!("doze {c}").trim_end());
        let r = r.concat();
        out.push_str(&if has(s, "untimed") { untime(&r) } else { r });
    }
    out
}

#[test]
fn transcripts() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/transcripts");
    let bless = std::env::var_os("DOZE_BLESS").is_some();
    let daemons = setup::sockets();
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    let mut failed = Vec::new();
    for f in files
        .iter()
        .filter(|f| f.extension().is_some_and(|e| e == "txt"))
    {
        let want = std::fs::read_to_string(f).unwrap().replace("\r\n", "\n");
        // A scenario with a running daemon needs the local control socket, which Windows has not yet.
        if !daemons && want.lines().any(|l| l.starts_with("@ daemon")) {
            continue;
        }
        // `@ unix`: `doze containers` against an engine is Unix's: on Windows it runs inside WSL.
        if cfg!(not(unix)) && want.lines().any(|l| l == "@ unix") {
            continue;
        }
        let got = transcript(&parse(&want));
        if got != want {
            if bless {
                std::fs::write(f, &got).unwrap();
            } else {
                failed.push(format!("--- {}\n{}", f.display(), diff(&want, &got)));
            }
        }
    }
    assert!(
        failed.is_empty(),
        "transcripts differ (DOZE_BLESS=1 rewrites them):\n{}",
        failed.join("\n")
    );
    assert!(files.len() >= 20, "the transcripts are missing");
}

/// What `doze containers …` printed, as `dzc …` must print it: the same words with the program's name swapped. The
/// context's description is the one text that names `doze containers` whichever door wrote it (it is how a context
/// is known to be doze's own).
#[cfg(unix)]
fn as_dzc(text: &str) -> String {
    const DESCRIPTION: &str = "(made by doze containers context)";
    text.replace(DESCRIPTION, "\u{0}")
        .replace("doze containers", "dzc")
        .replace('\u{0}', DESCRIPTION)
}

/// Both front doors, held to the same words: every command of every `containers*.txt` scenario is run a second time
/// through the standalone door (`dzc …`, `Invocation::dzc()`) in a sandbox of its own, piped and at a terminal, and
/// must exit with the same code and print what `doze containers …` printed with the program's name swapped. What
/// only the doze CLI has (`--json`'s refusal, `doze engine`) has no second run.
#[cfg(unix)]
#[test]
fn dzc_says_what_doze_containers_says() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/transcripts");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|f| {
            let name = f.file_name().unwrap().to_string_lossy().into_owned();
            name.starts_with("containers") && name.ends_with(".txt")
        })
        .collect();
    files.sort();
    assert!(files.len() >= 6, "the containers transcripts are missing");
    let mut ran = 0;
    for f in &files {
        let s = parse(&std::fs::read_to_string(f).unwrap());
        let piped = Terminals::default();
        let tty = Terminals {
            stdin: true,
            stdout: true,
            stderr: true,
        };
        for term in [piped, tty] {
            let (doze_sb, doze_host, _a) = setup::prepare(&s.setup);
            let (dzc_sb, dzc_host, _b) = setup::prepare(&s.setup);
            for c in &s.commands {
                let args: Vec<&str> = c.split_whitespace().collect();
                // The root help is drawn to the program name's width: each door's is held by its own test.
                let only_doze = args.contains(&"--json") || args.contains(&"--help");
                let (Some(&("containers" | "cs")), false) = (args.first(), only_doze) else {
                    continue;
                };
                let doze = fixture::run(&doze_sb, &doze_host, term, false, &args);
                let dzc = fixture::run_dzc(&dzc_sb, &dzc_host, term, &args[1..]);
                let want = (
                    doze.code,
                    as_dzc(&normalize(&doze.stdout, &doze_sb)),
                    as_dzc(&normalize(&doze.stderr, &doze_sb)),
                );
                let got = (
                    dzc.code,
                    normalize(&dzc.stdout, &dzc_sb),
                    normalize(&dzc.stderr, &dzc_sb),
                );
                assert_eq!(
                    got,
                    want,
                    "{}: dzc {} (terminal: {})",
                    f.display(),
                    args[1..].join(" "),
                    term.stdout
                );
                ran += 1;
            }
        }
    }
    assert!(ran >= 80, "only {ran} commands ran through both doors");
}

/// The first lines that differ, enough to see what moved.
fn diff(want: &str, got: &str) -> String {
    let (w, g): (Vec<_>, Vec<_>) = (want.lines().collect(), got.lines().collect());
    let at = w
        .iter()
        .zip(&g)
        .position(|(a, b)| a != b)
        .unwrap_or(w.len().min(g.len()));
    let from = at.saturating_sub(2);
    format!(
        "want:\n{}\ngot:\n{}",
        w.get(from..(at + 6).min(w.len()))
            .unwrap_or_default()
            .join("\n"),
        g.get(from..(at + 6).min(g.len()))
            .unwrap_or_default()
            .join("\n")
    )
}
