//! Settings › Machine's table (Go `serve.doctor` and `settings.tsx`'s `Doctor`): what doze set up on this machine,
//! part by part, each with the command that puts it in place. The names and the domains come from `doze --json
//! doctor` (the CLI's machine contract); the app's own part is whether a terminal finds `doze`.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::library::Doctor;

/// One part of the machine's setup (Go `view.Check`, with its fix).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Part {
    /// `names`, `domains` or `app`.
    pub section: &'static str,
    pub name: String,
    pub ok: bool,
    /// It works and wants a look: an amber dot, and its fix is part of Fix everything.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub attention: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Switched off on purpose: a neutral dot, nothing to do.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    /// Under Details: fingerprints, dates, where (never in the line).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub more: Vec<String>,
    /// The command that puts it in place in a terminal; Fix everything does the same from the app.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub fix: String,
}

/// Where a terminal finds `doze`, and whether that is the app's own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DozeAt {
    /// Where a terminal finds a `doze`: on `PATH`, or in `/usr/local/bin` or `/opt/homebrew/bin` (Go `dozeOnPath`).
    pub on_path: Option<PathBuf>,
    /// The app's own `doze` (its CLI), when a terminal does not find it there (none on the `PATH`, or another,
    /// older one ahead of it): what Repair links.
    pub own: Option<PathBuf>,
}

/// Where Repair puts doze so a terminal finds it.
pub const PATH_LINK: &str = "/usr/local/bin/doze";

impl DozeAt {
    /// Looks where a terminal does (`PATH` first, then the places a terminal's `PATH` has) and compares what it finds
    /// with the app's `own` `doze`. Nothing found is ever run: the app runs only itself.
    pub fn find(path_var: Option<&std::ffi::OsStr>, own: Option<&Path>) -> DozeAt {
        let mut terminal: Vec<PathBuf> = path_var
            .map(|p| std::env::split_paths(p).collect())
            .unwrap_or_default();
        terminal.extend([PATH_LINK, "/opt/homebrew/bin/doze"].map(|p| {
            Path::new(p)
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default()
        }));
        let on_path = terminal
            .into_iter()
            .map(|d| d.join("doze"))
            .find(|p| p.is_file());
        let mine = |o: &Path| {
            on_path
                .as_deref()
                .is_some_and(|p| crate::skew::same_program(p, o))
        };
        DozeAt {
            own: own.filter(|o| !mine(o)).map(Path::to_path_buf),
            on_path,
        }
    }
}

/// The table: the names steps and the domain steps doctor reported, each failing one with its fix, then the app's
/// part. `version` is the app's, as Go's row said it.
pub fn parts(doctor: &Doctor, at: &DozeAt, version: &str) -> Vec<Part> {
    let mut out: Vec<Part> = doctor
        .checks
        .iter()
        .filter(|c| matches!(c.section, "names" | "domains"))
        .map(|c| Part {
            section: c.section,
            name: c.name.clone(),
            ok: c.ok,
            attention: c.attention,
            off: c.off,
            text: c.text.clone(),
            more: c.more.clone(),
            fix: match (c.ok, c.section) {
                (true, _) if c.attention => c.fix.clone(),
                (true, _) => String::new(),
                (false, "names") if c.name == crate::library::HTTPS => {
                    crate::library::fix_of(c).into()
                }
                (false, "names") => "doze dns-setup".into(),
                (false, _) => "doze trust".into(),
            },
        })
        .collect();
    out.push(app_part(at, version));
    out.push(shell_part(doze_os::shell_env::known()));
    out
}

/// Needs you's machine parts (Go `MachineItems` reads the same doctor as Settings): doctor's names and domains, each with
/// the command that sets it up (none for names switched off), then the app's own part, whose fix is the `ln -s` that
/// puts doze on the PATH.
pub fn attention_parts(
    doctor: &Doctor,
    at: &DozeAt,
    version: &str,
) -> Vec<crate::attention::MachinePart> {
    let part = |section: &str, name: &str, ok: bool, text: &str, fix: &str| {
        crate::attention::MachinePart {
            section: section.into(),
            name: name.into(),
            ok,
            text: text.into(),
            fix: fix.into(),
            attention: false,
        }
    };
    let mut out: Vec<_> = doctor
        .checks
        .iter()
        .map(|c| {
            let fix = if c.attention {
                c.fix.as_str()
            } else {
                crate::library::fix_of(c)
            };
            crate::attention::MachinePart {
                attention: c.attention && !c.fix.is_empty(),
                ..part(c.section, &c.name, c.ok, &c.text, fix)
            }
        })
        .collect();
    let app = app_part(at, version);
    out.push(part(app.section, &app.name, app.ok, &app.text, &app.fix));
    out
}

/// The row "apps get your shell's PATH": where the PATH that the app's stacks start with came from
/// (`doze_os::shell_env`). The shell's answer is never waited for here: while it is coming the row says so.
pub fn shell_part(found: Option<&doze_os::shell_env::Found>) -> Part {
    let mut p = Part {
        section: "app",
        name: SHELL_PART.into(),
        ok: true,
        ..Part::default()
    };
    match found {
        None => p.text = "asking your login shell for its PATH…".into(),
        Some(f) => {
            p.attention = !f.ok();
            p.text = f.said();
            if let Some(path) = f.vars().get("PATH") {
                p.more.push(format!("PATH={path}"));
            }
        }
    }
    p
}

/// The name of [`shell_part`]'s row.
pub const SHELL_PART: &str = "apps get your shell's PATH";

fn app_part(at: &DozeAt, version: &str) -> Part {
    let mut p = Part {
        section: "app",
        name: "doze on PATH".into(),
        ok: true,
        ..Part::default()
    };
    match (&at.on_path, &at.own) {
        (Some(path), None) => {
            p.text = format!(
                "{}, the app's own doze ({version})",
                doze_os::fs::shown(path)
            );
        }
        (Some(other), Some(own)) => {
            p.ok = false;
            p.text = if other == Path::new(PATH_LINK) {
                format!("{PATH_LINK} is another, older doze: a terminal does not run the app's")
            } else {
                format!(
                    "a terminal runs {}, another, older doze: remove it, then link the app's",
                    doze_os::fs::shown(other)
                )
            };
            p.fix = format!("ln -sf {} {PATH_LINK}", own.display());
        }
        (None, Some(own)) => {
            p.ok = false;
            p.text = "not on your PATH: a terminal and scripts cannot find doze".into();
            p.fix = format!("ln -sf {} {PATH_LINK}", own.display());
        }
        (None, None) => {
            p.ok = false;
            p.text = "not on your PATH, and the app cannot name its own doze to link".into();
        }
    }
    p
}

/// The sections in the order the table shows them, with their headings and notes (Go `SECTIONS`, `SECTION_NOTES`).
pub fn sections(parts: &[Part]) -> Vec<(&'static str, &'static str, &'static str)> {
    let mut out = Vec::new();
    for p in parts {
        if !out.iter().any(|(s, _, _)| *s == p.section) {
            let (title, note) = match p.section {
                "names" => (".doze names", "shared with doze-cloud and doze-broker"),
                "domains" => ("domains", "declared by stacks on this Mac"),
                "app" => ("the app", ""),
                other => (other, ""),
            };
            out.push((p.section, title, note));
        }
    }
    out
}

/// What a part's dot says, everywhere the machine is shown (Settings › Machine, Home's Machine line): fine (nothing
/// to do), a look (works, and something wants tidying), missing, or off (switched off on purpose).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Fine,
    Look,
    Missing,
    Off,
}

/// The tone of a part from what doctor said of it.
#[must_use]
pub fn tone(ok: bool, attention: bool, off: bool) -> Tone {
    match (off, ok, attention) {
        (true, _, _) => Tone::Off,
        (_, false, _) => Tone::Missing,
        (_, true, true) => Tone::Look,
        (_, true, false) => Tone::Fine,
    }
}

/// How many parts are not in place.
pub fn to_do(parts: &[Part]) -> usize {
    parts.iter().filter(|p| !p.ok).count()
}

/// How many parts work and want a look that Fix everything tidies (an earlier certificate still trusted).
pub fn to_tidy(parts: &[Part]) -> usize {
    parts
        .iter()
        .filter(|p| p.ok && p.attention && !p.fix.is_empty())
        .count()
}

/// What Fix everything puts right: the parts missing and the ones to tidy, each with a fix.
pub fn to_fix(parts: &[Part]) -> usize {
    parts
        .iter()
        .filter(|p| (!p.ok || p.attention) && !p.fix.is_empty())
        .count()
}

/// Some part is missing or wants tidying and has a fix (Go `fixable`).
pub fn fixable(parts: &[Part]) -> bool {
    to_fix(parts) > 0
}

/// The sidebar's word for Machine: "2 to do", "1 to tidy", "all good".
pub fn side_word(parts: &[Part], left: usize) -> String {
    match to_do(parts) {
        0 if to_tidy(parts) > 0 => format!("{} to look at", to_tidy(parts)),
        0 if left > 0 => format!("{left} left behind"),
        0 => "all good".into(),
        n => format!("{n} to do"),
    }
}

/// The banner over the table: its line and the line under it (Go `settings.tsx`).
pub fn banner(parts: &[Part], can_repair: bool) -> (String, String) {
    match to_do(parts) {
        0 if to_tidy(parts) > 0 => {
            let n = to_tidy(parts);
            (
                format!(
                    "Nothing is failing. {n} thing{} a look.",
                    if n == 1 { " wants" } else { "s want" }
                ),
                if can_repair {
                    "Fix everything puts it right with anything else pending, behind one password: the same as doze doctor --fix."
                } else {
                    "From a terminal: doze doctor --fix, one sudo, puts it right with anything else pending."
                }
                .into(),
            )
        }
        0 => (
            "Everything is in place.".into(),
            "The same report as doze doctor.".into(),
        ),
        n => (
            format!(
                "{n} part{} not in place. Each row below says what puts it there.",
                if n == 1 { " is" } else { "s are" }
            ),
            if can_repair {
                "Fix everything runs the same setup as doze doctor --fix, behind one password, and says how each part came out."
            } else {
                "From a terminal: doze doctor --fix, one sudo; each row's fix is the command."
            }
            .into(),
        ),
    }
}

/// The banner once the look for leftovers is in: with every part in place but stacks' leftovers on the machine, it
/// does not say all is well (an owner's call past Go, whose banner looked at the parts alone). `left` is how many
/// things were left behind, of which `safe` Clean up clears (data is never cleared that way). The third value is
/// whether the banner warns.
pub fn banner_with(
    parts: &[Part],
    can_repair: bool,
    left: usize,
    safe: usize,
) -> (String, String, bool) {
    let n = to_do(parts) + to_tidy(parts);
    if n > 0 || left == 0 {
        let (a, b) = banner(parts, can_repair);
        return (a, b, n > 0);
    }
    let things = if left == 1 { "thing" } else { "things" };
    (
        format!("Every part is in place, but stacks left {left} {things} behind."),
        if safe > 0 {
            "Left behind, below, says what each is; Clean up stops the strays and removes stale routes, and data goes only one folder at a time."
        } else {
            "Left behind, below, says what each is; data goes only one folder at a time, after asking."
        }
        .into(),
        true,
    )
}

/// The report Copy report puts on the clipboard (Go `copyReport`).
pub fn report(parts: &[Part]) -> String {
    parts
        .iter()
        .map(|c| {
            let mark = match (c.ok, c.attention) {
                (true, false) => "✓",
                (true, true) => "!",
                (false, _) => "✗",
            };
            let mut line = format!("{mark} ");
            if !c.section.is_empty() {
                line.push_str(&format!("{} · ", c.section));
            }
            line.push_str(&c.name);
            if !c.text.is_empty() {
                line.push_str(&format!(" · {}", c.text));
            }
            if (!c.ok || c.attention) && !c.fix.is_empty() {
                line.push_str(&format!("   fix: {}", c.fix));
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
#[path = "machine_tests.rs"]
mod tests;
