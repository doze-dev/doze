//! What `uninstall` says: the list before the question, and what came of it.

use super::daemons::Unplaced;
use super::steps::{Goes, Stays, Step, Steps};
use crate::diag::{Diagnostic, ids};
use crate::paint::{Paint, pad, width};
use doze_os::fs::plain;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// A step that did not go through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Failed {
    pub(crate) step: Step,
    pub(crate) why: String,
    pub(crate) fix: String,
}

/// How the run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Ended {
    DryRun,
    /// There was nothing to take away.
    Nothing,
    Done,
    /// Some of it is still there.
    Left,
}

/// What `uninstall` found and did.
#[derive(Debug, Serialize)]
pub struct Report {
    did: Ended,
    #[serde(flatten)]
    steps: Steps,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) failed: Vec<Failed>,
    /// A dry run's: what would run as root.
    #[serde(skip_serializing_if = "Option::is_none")]
    root_script: Option<String>,
    #[serde(skip)]
    delete_data: bool,
    #[serde(skip)]
    person: Option<PathBuf>,
}

impl Report {
    fn new(did: Ended, steps: Steps, person: Option<PathBuf>) -> Report {
        Report {
            did,
            steps,
            failed: Vec::new(),
            root_script: None,
            delete_data: false,
            person,
        }
    }

    pub(super) fn dry(
        steps: Steps,
        root_script: Option<String>,
        person: Option<PathBuf>,
        delete_data: bool,
    ) -> Report {
        Report {
            root_script,
            delete_data,
            ..Report::new(Ended::DryRun, steps, person)
        }
    }

    pub(super) fn nothing(steps: Steps, person: Option<PathBuf>) -> Report {
        Report::new(Ended::Nothing, steps, person)
    }

    pub(super) fn done(
        steps: Steps,
        failed: Vec<Failed>,
        finished: bool,
        person: Option<PathBuf>,
    ) -> Report {
        let did = if finished && failed.is_empty() {
            Ended::Done
        } else {
            Ended::Left
        };
        Report {
            failed,
            ..Report::new(did, steps, person)
        }
    }

    pub(crate) fn human(&self, p: Paint) -> String {
        let person = self.person.as_deref();
        match self.did {
            Ended::DryRun => {
                let again = command(self.delete_data);
                if self.steps.goes.is_empty() {
                    return self.nothing_left(p);
                }
                format!(
                    "{}\n{} · {} does this\n",
                    list(&self.steps, person, p),
                    p.dim("dry run: nothing was changed"),
                    p.cmd(again)
                )
            }
            Ended::Nothing => self.nothing_left(p),
            Ended::Done => format!(
                "\n{}\n{}",
                p.bold("Doze is off this computer."),
                self.after(p, true)
            ),
            // The problem says what is left.
            Ended::Left => hand(&self.steps.by_hand, person, p),
        }
    }

    fn nothing_left(&self, p: Paint) -> String {
        format!(
            "There is nothing of doze here to take away.\n{}",
            self.after(p, false)
        )
    }

    /// What stays, and what is left for the person.
    fn after(&self, p: Paint, gone: bool) -> String {
        let person = self.person.as_deref();
        let mut out = String::new();
        if !self.steps.stays.is_empty() {
            out.push_str(&format!("\n{}\n", p.bold("Still here")));
            out.push_str(&rows(stays(&self.steps.stays), person));
        }
        if self.steps.stays.iter().any(|s| s.data) {
            let how = if gone {
                "To delete your data later, delete those folders."
            } else {
                "doze uninstall --delete-data deletes your data too."
            };
            out.push_str(&format!("  {}\n", p.dim(how)));
        }
        if gone {
            out.push_str(&format!("  {}\n", p.dim(PROJECTS_KEEP)));
        }
        out.push_str(&hand(&self.steps.by_hand, person, p));
        out
    }
}

const PROJECTS_KEEP: &str = "doze.hcl and .doze/ in your projects' folders stay as they are.";

/// What goes, what stays, and what is another's to remove.
pub(super) fn list(s: &Steps, person: Option<&Path>, p: Paint) -> String {
    let mut out = format!("{}\n", p.bold("This goes"));
    out.push_str(&rows(goes(&s.goes), person));
    if !s.stays.is_empty() {
        out.push_str(&format!("\n{}\n", p.bold("This stays")));
        out.push_str(&rows(stays(&s.stays), person));
    }
    out.push_str(&format!("  {}\n", p.dim(PROJECTS_KEEP)));
    out.push_str(&hand(&s.by_hand, person, p));
    out
}

type Row<'a> = (&'a str, &'a str);

fn goes(all: &[Goes]) -> Vec<Row<'_>> {
    all.iter()
        .map(|g| (g.what.as_str(), g.detail.as_str()))
        .collect()
}

fn stays(all: &[Stays]) -> Vec<Row<'_>> {
    all.iter()
        .map(|s| (s.what.as_str(), s.detail.as_str()))
        .collect()
}

/// Two columns.
fn rows(all: Vec<Row<'_>>, person: Option<&Path>) -> String {
    let all: Vec<_> = all.into_iter().map(|(a, b)| (plain(a), b)).collect();
    let col = all.iter().map(|(a, _)| width(a)).max().unwrap_or(0) + 2;
    all.into_iter()
        .map(|(what, detail)| {
            let line = format!("  {}{}", pad(&what, col), tilde(detail, person));
            format!("{}\n", line.trim_end())
        })
        .collect()
}

fn hand(all: &[String], person: Option<&Path>, p: Paint) -> String {
    if all.is_empty() {
        return String::new();
    }
    let lines: String = all
        .iter()
        .map(|l| format!("  {}\n", tilde(l, person)))
        .collect();
    format!("\n{}\n{lines}", p.bold("Yours to do"))
}

/// `text` with the person's home folder written `~`, wherever a path in it starts there. Not in quotes, where a shell reads `~`
/// as a name.
fn tilde(text: &str, person: Option<&Path>) -> String {
    let text = plain(text);
    match person.map(doze_os::fs::shown).filter(|h| h.len() > 1) {
        Some(home) => {
            let sep = std::path::MAIN_SEPARATOR;
            let mut out = String::with_capacity(text.len());
            for (n, part) in text.split(&format!("{home}{sep}")).enumerate() {
                if n > 0 {
                    // Not in the middle of another path (`/Volumes/old/Users/me/`).
                    let starts = out.is_empty() || out.ends_with([' ', '\n', '(', '=']);
                    out.push_str(if starts { "~" } else { &home });
                    out.push(sep);
                }
                out.push_str(part);
            }
            out
        }
        None => text.into_owned(),
    }
}

/// The command that was run: with the data when that was asked for, for the next run is asked anew.
pub(super) fn command(delete_data: bool) -> &'static str {
    match delete_data {
        true => "doze uninstall --delete-data",
        false => "doze uninstall",
    }
}

/// What an uninstall that is stopped has done by then.
pub(super) fn gone(all: &[String]) -> String {
    match all {
        [] => "nothing was changed".to_owned(),
        all => format!("done before that: {}", plain(&all.join("; "))),
    }
}

/// Something runs, and what it is cannot be told.
pub(super) fn unplaced(u: &Unplaced) -> Diagnostic {
    Diagnostic::new(
        ids::NOT_ALL_REMOVED,
        format!("{}: nothing was changed", plain(&u.who)),
    )
    .note("its files would be taken from under it")
    .fix(format!("{}, then doze uninstall again", plain(&u.fix)))
}

/// The locks in the doze home cannot be written, so no backup that begins now would be kept from it.
pub(super) fn unwritable(home: &Path, why: &std::io::Error) -> Diagnostic {
    let at = doze_os::fs::shown(&home.join("locks"));
    Diagnostic::new(
        ids::NOT_ALL_REMOVED,
        format!("{at} cannot be written to: nothing was changed"),
    )
    .note(why.to_string())
    .fix("free some space on that disk, or make the folder writable, then doze uninstall again")
}

/// These started after the list was shown.
pub(super) fn started(who: &[String]) -> Diagnostic {
    Diagnostic::new(
        ids::NOT_ALL_REMOVED,
        format!(
            "{} started since you were asked, and doze is still in use: nothing was changed",
            plain(&who.join(", "))
        ),
    )
    .fix("run doze uninstall again: it shows what goes now")
}

/// These go now, and the list did not say so.
pub(super) fn not_shown(what: &[String], delete_data: bool) -> Diagnostic {
    let what = plain(&what.join(", ")).into_owned();
    let said = format!("{what}: that would go now, and was not in the list: nothing was changed");
    let again = command(delete_data);
    Diagnostic::new(ids::NOT_ALL_REMOVED, said)
        .fix(format!("run {again} again: it shows what goes now"))
}

/// The question of the data, of its own.
pub(super) fn data_question(s: &Steps, asked: bool, person: Option<&Path>, p: Paint) -> String {
    let word = p.bold(super::WORD);
    let data = s.goes.iter().filter(|g| g.step == Step::Data);
    let data: Vec<Goes> = data.cloned().collect();
    let rows = rows(goes(&data), person);
    match asked {
        true => format!(
            "This deletes your data, and it cannot be undone:\n{rows}Type {word} to go on: "
        ),
        false => format!(
            "Your data stays:\n{rows}Type {word} to delete it too, or press Enter to keep it: "
        ),
    }
}

pub(super) fn declined(p: Paint) -> String {
    p.dim("nothing was changed").into_owned()
}

/// What to do about a part that did not go.
pub(super) fn by_hand(step: Step) -> &'static str {
    match step {
        Step::Socket => "doze containers default --undo",
        Step::Engine => "doze containers uninstall",
        Step::Context => "doze containers context --remove",
        Step::Names => "doze dns-setup --uninstall",
        Step::Link => "sudo rm /usr/local/bin/doze",
        _ => "",
    }
}

/// The run's problem when something is left.
pub(super) fn problem(failed: &[Failed], delete_data: bool) -> Option<Diagnostic> {
    let count = match failed.len() {
        0 => return None,
        1 => "1 thing is".to_owned(),
        n => format!("{n} things are"),
    };
    let mut d = Diagnostic::new(
        ids::NOT_ALL_REMOVED,
        format!("{count} still here, and doze with it"),
    );
    for f in failed {
        let fix = if f.fix.is_empty() {
            String::new()
        } else {
            format!(" ({})", f.fix)
        };
        d = d.note(plain(&format!("{}{fix}", f.why)).into_owned());
    }
    let again = command(delete_data);
    Some(d.fix(format!(
        "put that right, then run {again} again: it takes away what is left"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_home_is_shortened_only_where_a_path_starts() {
        let sep = std::path::MAIN_SEPARATOR;
        let home = format!("{sep}Users{sep}me");
        let at = format!("{home}{sep}x");
        for (before, short) in [
            ("", true),
            ("a file: ", true),
            ("DOZE_AT=", true),
            ("doze (", true),
            ("/Volumes/old", false),
            ("rm '", false),
        ] {
            let want = match short {
                true => format!("{before}~{sep}x"),
                false => format!("{before}{at}"),
            };
            let said = tilde(&format!("{before}{at}"), Some(Path::new(&home)));
            assert_eq!(said, want);
        }
    }
}
