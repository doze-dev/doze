//! A shell in a container, opened from the live view (`container.exec` with a terminal). A sleeping container is
//! woken by it, and that wait is named while it lasts and said afterwards as every wake is said.

use crate::format::span;
use crate::text::Line;
use doze_containers_proto::control::{ContainerPhase, ContainerView, Sleep};
use doze_display::{Look, Tone};

/// The program a shell is: the one every image with a shell has.
pub const PROGRAM: &str = "sh";

/// What the legend says `s` does for `c`, when it can do anything: a sleeper is woken, and the key says so.
#[must_use]
pub fn key(c: &ContainerView) -> Option<String> {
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
pub fn waking(c: &ContainerView) -> Line {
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
pub fn leaving(c: &ContainerView) -> Line {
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
pub fn none(c: &ContainerView, engine_said: &str) -> String {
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
        assert_eq!(
            none(&db, said),
            "shop-db-1 has no sh to open (its image carries no shell): unable to start container process: exec: \"sh\": executable file not found in $PATH"
        );
    }
}
