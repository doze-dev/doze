//! Nothing doze shows from doctor or a privileged run carries Windows' verbatim `\\?\` prefix: a canonicalised
//! Windows path (a home, a log, a certificate's file) quoted in a check's line, its details, a run's report or an error
//! is shown without it, in the text a terminal prints and in the JSON a program reads. On every system, so the rule
//! is held where there is no Windows to make such a path.

use crate::cmd::doctor::Report;
use crate::cmd::setup::Ran;
use crate::diag::{Diagnostic, ids};
use crate::paint::Paint;
use doze_doctor::{Check, State};

const HOME: &str = r"\\?\C:\Users\runneradmin\.doze";
const SHARE: &str = r"\\?\UNC\server\share\doze";

fn clean(what: &str, text: &str) {
    assert!(!text.contains(r"\\?\"), "{what}: {text}");
    assert!(!text.contains(r"\\\\?\\"), "{what} (JSON-escaped): {text}");
}

#[test]
fn a_verbatim_path_is_never_shown_anywhere() {
    let checks = vec![
        Check::new("home", State::Ok, format!("{HOME} (made on first use)")),
        Check::new(
            "names: network",
            State::Fail,
            format!("not running (see {HOME}\\netd.log)"),
        )
        .fix("doze dns-setup"),
        Check::new(
            "leftovers: set aside",
            State::Warn,
            "a folder was set aside",
        )
        .more(vec![
            format!("folder: {SHARE}\\projects\\x"),
            format!("{HOME}\\ca"),
        ]),
    ];
    let report = Report::new(checks.clone());
    clean("doctor text", &report.human(Paint::new(false)));
    clean(
        "doctor JSON",
        &serde_json::to_string(&report).unwrap_or_default(),
    );
    let ran = Ran {
        said: vec![format!(
            "› the earlier certificate {HOME}\\forget\\x.crt is removed"
        )],
        checks,
    };
    clean("run text", &ran.human(Paint::new(false)));
    clean("run JSON", &serde_json::to_string(&ran).unwrap_or_default());
    let d = Diagnostic::new(
        ids::SETUP_FAILED,
        format!("setup ran, but see {HOME}\\netd.log"),
    )
    .fix(format!("open {SHARE}"));
    clean("error", &format!("{d:?}"));
}
