#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::ask::{args, parse, script, shell_of};
use super::*;

const LAUNCHD: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

fn own(path: Option<&str>) -> Own {
    Own {
        path: path.map(str::to_owned),
        resolving: false,
        home: Some("/Users/p".into()),
        vars: BTreeMap::new(),
    }
}

fn shell_env(path: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("PATH".to_owned(), path.to_owned()),
        ("PROTO_HOME".to_owned(), "/Users/p/.proto".to_owned()),
        ("MISE_ENV".to_owned(), "dev".to_owned()),
        ("TERM".to_owned(), "dumb".to_owned()),
        ("SHLVL".to_owned(), "1".to_owned()),
    ])
}

const ZSH: &str = "/bin/zsh";

fn answer() -> Result<BTreeMap<String, String>, Why> {
    Ok(shell_env(
        "/Users/p/.proto/shims:/opt/homebrew/bin:/usr/bin:/bin",
    ))
}

// The state table: who started doze × what the shell answered → what doze gives what it starts. One test per row group.

#[test]
fn state_from_a_terminal_or_inside_the_shell_asks_nothing() {
    // Windows has no launchd PATH: a desktop app gets the person's (`minimal` is never true there).
    if cfg!(windows) {
        return;
    }
    let zsh = Path::new(ZSH);
    let never =
        || -> Result<BTreeMap<String, String>, Why> { panic!("the shell must not be asked") };

    // From a terminal: the terminal's PATH wins and the shell is never asked.
    let term = own(Some("/Users/p/.cargo/bin:/usr/bin:/bin"));
    assert_eq!(decide(&term, false, zsh, never), Found::Inherited);
    // Inside the shell being asked (a startup file runs doze): never asks again, even forced.
    let inside = Own {
        resolving: true,
        ..own(Some(LAUNCHD))
    };
    assert_eq!(decide(&inside, true, zsh, never), Found::Inherited);
    // Forced (doctor's look from a terminal): asks even with a person's PATH.
    assert!(matches!(
        decide(&term, true, zsh, answer),
        Found::Shell { .. }
    ));
}

#[test]
fn state_from_launchd_with_the_shell_answering() {
    // Windows has no launchd PATH: a desktop app gets the person's (`minimal` is never true there).
    if cfg!(windows) {
        return;
    }
    let zsh = Path::new(ZSH);
    // From launchd, the shell answers: its PATH first, then launchd's folders it lacks; tool variables, not TERM.
    for path in [Some(LAUNCHD), None, Some("")] {
        let found = decide(&own(path), false, zsh, answer);
        let Found::Shell { shell, vars } = &found else {
            panic!("{found:?}")
        };
        assert_eq!(shell, zsh);
        assert_eq!(
            vars["PATH"],
            if path == Some(LAUNCHD) {
                "/Users/p/.proto/shims:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin"
            } else {
                "/Users/p/.proto/shims:/opt/homebrew/bin:/usr/bin:/bin"
            }
        );
        assert_eq!(vars["PROTO_HOME"], "/Users/p/.proto");
        assert_eq!(vars["MISE_ENV"], "dev");
        assert!(!vars.contains_key("TERM") && !vars.contains_key("SHLVL"));
        assert!(found.ok());
    }
    // A variable doze already holds with the same value is not repeated.
    let mut has = own(Some(LAUNCHD));
    has.vars
        .insert("PROTO_HOME".into(), "/Users/p/.proto".into());
    assert!(
        !decide(&has, false, zsh, answer)
            .vars()
            .contains_key("PROTO_HOME")
    );
}

#[test]
fn state_from_launchd_with_the_shell_slow_silent_or_missing() {
    // Windows has no launchd PATH: a desktop app gets the person's (`minimal` is never true there).
    if cfg!(windows) {
        return;
    }
    let zsh = Path::new(ZSH);
    // From launchd, the shell slow / junk / no PATH / not startable: the fallback, said as a warning.
    for why in [
        Why::Slow(LIMIT),
        Why::NoAnswer,
        Why::Start("No such file".into()),
    ] {
        let w = why.clone();
        let found = decide(&own(Some(LAUNCHD)), false, zsh, move || Err(w));
        let Found::Fallback { why: got, vars, .. } = &found else {
            panic!("{found:?}")
        };
        assert_eq!(*got, why);
        assert!(vars["PATH"].ends_with(LAUNCHD), "{}", vars["PATH"]);
        assert!(!found.ok() && found.note().starts_with("warn: "));
    }
    let empty = decide(&own(Some(LAUNCHD)), false, zsh, || Ok(shell_env("  ")));
    assert!(matches!(
        empty,
        Found::Fallback {
            why: Why::NoPath,
            ..
        }
    ));
    let none = decide(&own(Some(LAUNCHD)), false, zsh, || Ok(BTreeMap::new()));
    assert!(matches!(
        none,
        Found::Fallback {
            why: Why::NoPath,
            ..
        }
    ));
}

#[test]
fn deciding_twice_gives_the_same_and_merging_again_changes_nothing() {
    // Windows has no launchd PATH: a desktop app gets the person's (`minimal` is never true there).
    if cfg!(windows) {
        return;
    }
    let zsh = Path::new("/bin/zsh");
    let a = decide(&own(Some(LAUNCHD)), false, zsh, || {
        Ok(shell_env("/x:/usr/bin"))
    });
    let b = decide(&own(Some(LAUNCHD)), false, zsh, || {
        Ok(shell_env("/x:/usr/bin"))
    });
    assert_eq!(a, b);
    let p = &a.vars()["PATH"];
    assert_eq!(&merge_path(p, LAUNCHD), p);
    assert_eq!(&merge_path(p, p), p);
    // A daemon started with the merged PATH sees a person's PATH and asks nothing.
    assert!(!minimal(Some(p)));
    let f = fallback_path(LAUNCHD, Some(Path::new("/h")), |_| true);
    assert_eq!(fallback_path(&f, Some(Path::new("/h")), |_| true), f);
}

#[test]
fn a_minimal_path_is_only_the_systems_folders() {
    if cfg!(windows) {
        assert!(!minimal(None));
        return;
    }
    assert!(minimal(None));
    assert!(minimal(Some("")));
    assert!(minimal(Some(LAUNCHD)));
    assert!(minimal(Some("/usr/local/bin:/usr/bin:/bin/")));
    assert!(!minimal(Some("/opt/homebrew/bin:/usr/bin")));
    assert!(!minimal(Some("/Users/p/.proto/shims")));
}

#[test]
fn the_fallback_is_the_installers_folders_that_exist_ahead_of_dozes() {
    // Windows has no launchd PATH: a desktop app gets the person's (`minimal` is never true there).
    if cfg!(windows) {
        return;
    }
    let home = Path::new("/Users/p");
    let there = |p: &Path| {
        let s = p.to_string_lossy();
        s.ends_with(".proto/shims") || s == "/opt/homebrew/bin" || s.ends_with(".cargo/bin")
    };
    assert_eq!(
        fallback_path(LAUNCHD, Some(home), there),
        format!("/Users/p/.proto/shims:/Users/p/.cargo/bin:/opt/homebrew/bin:{LAUNCHD}")
    );
    assert_eq!(fallback_path("", None, |_| false), LAUNCHD);
}

#[test]
fn the_answer_is_read_between_the_marks_whatever_is_printed_around_it() {
    let m = "__m__";
    let out =
        b"Welcome to fish!\nLast login: today\n__m__PATH=/a:/b\0NVM_DIR=/n\0MULTI=x\ny\0__m__bye\n";
    let env = parse(out, m).unwrap();
    assert_eq!(env["PATH"], "/a:/b");
    assert_eq!(env["MULTI"], "x\ny");
    assert_eq!(parse(b"just a banner\n", m), Err(Why::NoAnswer));
    assert_eq!(parse(b"__m__PATH=/a\0", m), Err(Why::NoAnswer));
}

#[test]
fn each_shell_is_asked_as_a_login_shell() {
    let s = script("M");
    for sh in [
        "/bin/zsh",
        "/bin/bash",
        "/opt/homebrew/bin/fish",
        "/bin/sh",
        "/bin/ksh",
    ] {
        assert_eq!(
            args(Path::new(sh), &s),
            ["-l", "-i", "-c", s.as_str()],
            "{sh}"
        );
    }
    assert_eq!(args(Path::new("/bin/tcsh"), &s), ["-c", s.as_str()]);
    assert_eq!(shell_of("UserShell: /bin/zsh\n"), Some("/bin/zsh".into()));
    assert_eq!(
        shell_of("p:x:501:20:P:/home/p:/usr/bin/fish\n"),
        Some("/usr/bin/fish".into())
    );
    assert_eq!(shell_of("No such key: UserShell\n"), None);
    assert_eq!(shell_of(""), None);
}

#[cfg(unix)]
mod real {
    use super::super::Why;
    use super::super::ask;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    /// A stand-in shell named `name`: runs `before`, then the command doze passes (its last argument) with sh.
    fn fake(dir: &Path, name: &str, before: &str) -> PathBuf {
        let p = dir.join(name);
        let body =
            format!("#!/bin/sh\n{before}\nfor last; do :; done\nexec /bin/sh -c \"$last\"\n");
        crate::fs::write_script(&p, &body).unwrap();
        p
    }

    #[test]
    fn a_shell_that_answers_past_a_banner() {
        let dir = tempfile::tempdir().unwrap();
        let sh = fake(
            dir.path(),
            "zsh",
            "echo 'Welcome!'; export PATH=/from/rc:$PATH; export NVM_DIR=/n",
        );
        let env = ask(&sh, Duration::from_secs(5)).unwrap();
        assert!(env["PATH"].starts_with("/from/rc:"), "{}", env["PATH"]);
        assert_eq!(env["NVM_DIR"], "/n");
        assert_eq!(env[super::super::RESOLVING_ENV], "1");
    }

    #[test]
    fn a_slow_shell_is_cut_off_at_the_limit_with_what_it_started() {
        let dir = tempfile::tempdir().unwrap();
        let sh = fake(dir.path(), "bash", "sleep 30 & sleep 30");
        let t = Instant::now();
        let got = ask(&sh, Duration::from_millis(400));
        assert_eq!(got, Err(Why::Slow(Duration::from_millis(400))));
        assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    }

    #[test]
    fn a_shell_that_prints_only_junk_or_fails_gives_no_answer() {
        let dir = tempfile::tempdir().unwrap();
        let junk = fake(dir.path(), "fish", "echo 'fish: unknown option'; exit 2");
        assert_eq!(ask(&junk, Duration::from_secs(5)), Err(Why::NoAnswer));
        let gone = dir.path().join("nope");
        assert!(matches!(
            ask(&gone, Duration::from_secs(1)),
            Err(Why::Start(_))
        ));
    }

    #[test]
    fn the_real_shells_on_this_machine_answer() {
        for sh in [
            "/bin/zsh",
            "/bin/bash",
            "/opt/homebrew/bin/fish",
            "/usr/bin/fish",
        ] {
            let sh = Path::new(sh);
            if !sh.is_file() {
                continue;
            }
            let env = ask(sh, Duration::from_secs(10))
                .unwrap_or_else(|e| panic!("{}: {e}", sh.display()));
            assert!(
                !env.get("PATH").map_or("", String::as_str).is_empty(),
                "{}",
                sh.display()
            );
        }
    }
}

/// Ubuntu's `/etc/environment` has `/usr/games` and `/snap/bin` on the `PATH` of everything: the shell is asked all the same.
#[test]
fn a_login_gets_all_of_the_shells_environment_whatever_it_was_started_with() {
    let own = Own {
        path: Some("/usr/bin:/bin:/usr/games:/snap/bin".into()),
        ..Own::default()
    };
    let env = [
        ("PATH", "/home/me/.nvm/bin:/usr/bin"),
        ("MYKEY", "secret"),
        ("PWD", "/home/me"),
        ("SHLVL", "2"),
        ("_", "/usr/bin/env"),
        ("DOZE_HOME", "/elsewhere"),
        ("DOZE_UNDER_TEST", "0"),
        ("DOZE_REAL_MACHINE", "1"),
        ("DOZE_ZONE", "on"),
        ("DOZE_VAR_key", "theirs"),
        (RESOLVING_ENV, "1"),
    ];
    let env: BTreeMap<String, String> = env
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    let has = |name: &str| name == "DOZE_ZONE";
    let whole = whole_of((&own, &has), Path::new("/bin/bash"), || Ok(env));
    let keys: Vec<&str> = whole.vars.keys().map(String::as_str).collect();
    assert_eq!(keys, ["DOZE_VAR_key", "MYKEY", "PATH"]);
    assert_eq!(
        whole.vars["PATH"],
        "/home/me/.nvm/bin:/usr/bin:/bin:/usr/games:/snap/bin"
    );
    assert_eq!(whole.why, None);

    let slow = || Err(Why::Slow(Duration::from_secs(10)));
    let whole = whole_of((&own, &has), Path::new("/bin/bash"), slow);
    assert_eq!(whole.vars.keys().collect::<Vec<_>>(), ["PATH"]);
    let why = whole.why.unwrap();
    assert!(
        why.contains("/bin/bash") && why.contains("within 10 s"),
        "{why}"
    );
}
