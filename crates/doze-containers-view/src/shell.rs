//! A shell in a container, opened from the live view (`container.exec` with a terminal). A sleeping container is
//! woken by it, and that wait is named while it lasts and said afterwards as every wake is said.

use crate::Container;
use crate::format::span;
use crate::text::Line;
use doze_containers_proto::control::{ContainerPhase, Sleep};
use doze_display::{Look, Tone};

/// The program a shell is: the one every image with a shell has.
pub const PROGRAM: &str = "sh";

/// What the legend says `s` does for `c`, when it can do anything: a sleeper is woken, and the key says so.
#[must_use]
pub fn key(c: &Container) -> Option<String> {
    match c.phase {
        ContainerPhase::Running | ContainerPhase::Dozing | ContainerPhase::Waking => {
            Some("shell".to_owned())
        }
        ContainerPhase::Asleep => Some("shell (wakes it)".to_owned()),
        ContainerPhase::Created | ContainerPhase::Exited => None,
    }
}

/// `◌ waking shop-db-1`: said while the exec waits for a sleeper.
#[must_use]
pub fn waking(c: &Container) -> Line {
    Line::new().span(
        Tone::Cool,
        format!(
            "{} {} {}",
            Look::Waking.glyph(),
            Look::Waking.word(),
            c.name
        ),
    )
}

/// Said when the shell takes a moment to open: the way back.
#[must_use]
pub fn opening(c: &Container) -> Line {
    Line::new().dim(format!(
        "opening a shell in {} · ctrl-c goes back to the list",
        c.name
    ))
}

/// Said on the terminal when the engine has not answered for long, before the shell opens or while it runs.
#[must_use]
pub fn silent() -> Line {
    let l = Line::new().span(Tone::Warn, "the engine does not answer");
    l.dim(" · ctrl-c goes back to the list")
}

/// Said in the list after a shell that was left because nothing answered.
#[must_use]
pub fn left_silent(c: &Container) -> String {
    format!(
        "the engine does not answer: the shell in {} was left",
        c.name
    )
}

/// `● awake`, and after it the wake as it is said everywhere, when the shell woke the container.
#[must_use]
pub fn awake(woke: Option<Line>) -> Line {
    let l = Line::new().span(
        Look::Awake.tone(),
        format!("{} {}", Look::Awake.glyph(), Look::Awake.word()),
    );
    match woke {
        Some(w) => l.text(" · ").then(w),
        None => l,
    }
}

/// The line before the shell's own output: how to leave, and when the container sleeps again if it has a rule.
#[must_use]
pub fn leaving(c: &Container) -> Line {
    let again = match c.sleep {
        Sleep::After(secs) => format!(
            " · the container sleeps again after {} idle",
            span(u64::from(secs) * 1000)
        ),
        Sleep::Default | Sleep::Never => String::new(),
    };
    Line::new().dim(format!("ctrl-d leaves the shell{again}"))
}

/// The image has no shell: said plainly, with the engine's own words after.
#[must_use]
pub fn none(c: &Container, engine_said: &str) -> String {
    format!(
        "{} has no {PROGRAM} to open (its image carries no shell): {}",
        c.name,
        engine_said.trim()
    )
}

/// Whether what the engine wrote in place of a shell says the program is not there.
#[must_use]
pub fn is_missing(engine_said: &str) -> bool {
    engine_said.contains("executable file not found") || engine_said.contains("no such file")
}

/// Whether what came in place of a program's output is the engine saying that it could not be started.
#[must_use]
pub fn not_started(said: &str) -> bool {
    said.starts_with("unable to start container process")
}

/// The programs the app's Shell tab opens, in the order tried: bash where the image has it, else sh.
pub const PROGRAMS: [&str; 2] = ["bash", "sh"];

/// The app's Shell tab: what it says above (or in place of) the terminal.
pub mod tab {
    /// The container is asleep: a shell would wake it, so the tab waits to be asked.
    pub const ASLEEP: &str = "Asleep — a shell wakes it.";
    /// The container is stopped (or was made and never started).
    pub const STOPPED: &str = "Stopped — start it to open a shell.";
    /// The engine no longer has it.
    pub const GONE: &str = "The engine no longer has this container.";
    /// While the shell opens.
    pub const OPENING: &str = "opening a shell…";
    /// While the shell opens in a sleeping container.
    pub const WAKING: &str = "waking it for a shell…";
    /// While a doze stack's asleep container is woken by its stack, before a shell opens in it.
    pub const WAKING_STACK: &str = "waking it through its stack for a shell…";
    /// A doze stack's container asleep: its stack wakes it, then a shell opens.
    pub const ASLEEP_STACK: &str = "Asleep — Start shell wakes it through its stack.";
    /// The container went to sleep (or stopped) while a shell ran in it.
    pub const SLEPT: &str = "it went to sleep, and the shell ended";
    /// The button that opens a shell in a sleeping container.
    pub const START_SHELL: &str = "Start shell";
    /// The button that starts a stopped container.
    pub const START: &str = "Start";
    /// The button that opens a new shell after one ended.
    pub const START_AGAIN: &str = "Start again";

    /// `exited 0`; `ended` when the engine did not say how.
    #[must_use]
    pub fn exited(code: Option<i32>) -> String {
        match code {
            Some(c) => format!("exited {c}"),
            None => "ended".to_owned(),
        }
    }

    /// The image has no shell, in the tab's words: the engine's after.
    #[must_use]
    pub fn no_shell(engine_said: &str) -> String {
        format!(
            "Its image has no shell (no {} or {}): {}",
            super::PROGRAMS[0],
            super::PROGRAMS[1],
            engine_said.trim()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::tests::container;

    /// Board tui-06's words.
    #[test]
    fn a_shell_names_the_wait_and_how_to_leave() {
        let mut db = container("shop-db-1", ContainerPhase::Asleep);
        db.sleep = Sleep::After(300);
        assert_eq!(key(&db).as_deref(), Some("shell (wakes it)"));
        assert_eq!(waking(&db).plain(), "◌ waking shop-db-1");
        let woke = Line::of("woke in 702 ms for ").bright("a shell opened in it");
        assert_eq!(
            awake(Some(woke)).plain(),
            "● awake · woke in 702 ms for a shell opened in it"
        );
        assert_eq!(awake(None).plain(), "● awake");
        assert_eq!(
            leaving(&db).plain(),
            "ctrl-d leaves the shell · the container sleeps again after 5m idle"
        );
        db.sleep = Sleep::Default;
        db.phase = ContainerPhase::Running;
        assert_eq!(leaving(&db).plain(), "ctrl-d leaves the shell");
        assert_eq!(key(&db).as_deref(), Some("shell"));
        db.phase = ContainerPhase::Exited;
        assert_eq!(key(&db), None);
        let said =
            "unable to start container process: exec: \"sh\": executable file not found in $PATH\n";
        assert!(is_missing(said) && !is_missing("# "));
        assert!(not_started(said) && !not_started("sh: unable to start"));
        assert_eq!(tab::exited(Some(0)), "exited 0");
        assert_eq!(tab::exited(Some(1)), "exited 1");
        assert_eq!(tab::exited(None), "ended");
        assert_eq!(
            tab::no_shell(said),
            "Its image has no shell (no bash or sh): unable to start container process: exec: \"sh\": executable file not found in $PATH"
        );
        assert_eq!(
            none(&db, said),
            "shop-db-1 has no sh to open (its image carries no shell): unable to start container process: exec: \"sh\": executable file not found in $PATH"
        );
    }
}
