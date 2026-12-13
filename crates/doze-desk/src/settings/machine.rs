//! Settings › Machine's table (Go `serve.doctor` and `settings.tsx`'s `Doctor`): what doze set up on this machine,
//! part by part, each with the command that puts it in place. The names and the domains come from `doze --json
//! doctor` (the CLI's machine contract), as does whether a terminal finds `doze`; the app's own part is its shell's PATH.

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
    /// The project folders a domain part is about (doctor's): what Fix everything sets up.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stacks: Vec<String>,
}

/// Where Repair puts doze so a terminal finds it (doctor's, the one place it is said).
pub const PATH_LINK: &str = doze_doctor::PATH_LINK;

/// The table: every machine part doctor reported (the names, each stack's domains, where a terminal finds doze), each
/// with the fix doctor named for it, then the app's shell part. Nothing here judges a part or words a fix.
pub fn parts(doctor: &Doctor) -> Vec<Part> {
    let mut out: Vec<Part> = doctor
        .checks
        .iter()
        .filter(|c| matches!(c.section, "names" | "domains" | "app"))
        .map(|c| Part {
            section: c.section,
            name: c.name.clone(),
            ok: c.ok,
            attention: c.attention,
            off: c.off,
            text: c.text.clone(),
            more: c.more.clone(),
            fix: c.fix.clone(),
            stacks: c.stacks.clone(),
        })
        .collect();
    out.push(shell_part(doze_os::shell_env::known()));
    // The table's order is the sections', whatever order doctor printed its lines in (stable within a section).
    out.sort_by_key(|p| match p.section {
        "names" => 0,
        "domains" => 1,
        _ => 2,
    });
    out
}

/// Needs you's machine parts (Go `MachineItems` reads the same doctor as Settings): doctor's parts, each with the
/// command doctor named for it.
pub fn attention_parts(doctor: &Doctor) -> Vec<crate::attention::MachinePart> {
    doctor
        .checks
        .iter()
        .map(|c| crate::attention::MachinePart {
            section: c.section.into(),
            name: c.name.clone(),
            ok: c.ok,
            text: c.text.clone(),
            fix: c.fix.clone(),
            attention: c.attention && !c.fix.is_empty(),
        })
        .collect()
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
