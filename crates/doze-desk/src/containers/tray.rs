//! The menu bar's Containers section (storyboard app-14): each Compose project and each lone container in the
//! shape of a stack's line, then the engine's one line.

use doze_containers_view::{Tone, home, machine};

use super::state::EngineState;
use crate::tray::{Cmd, Entry};

/// The section's entries as of `now_ms`: nothing when no engine answers and there is no container. They go
/// after the stacks, before the menu's own commands ([`splice`]).
#[must_use]
pub fn entries(e: &EngineState, now_ms: u64) -> Vec<Entry> {
    let rows = home::rows(
        &e.containers,
        now_ms,
        home::At {
            home: None,
            fronted: e.fronted,
        },
    );
    if rows.is_empty() && e.engine.is_none() {
        return Vec::new();
    }
    let mut out = vec![Entry::Separator, Entry::Header("Containers".to_owned())];
    for r in &rows {
        // A project says what runs in it; a lone container that is awake is said by its mark alone.
        let state = r.running.plain().replace(" · ", ", ");
        let lone_and_awake = r.sub == "on its own" && r.mark.tone == Tone::Good;
        out.push(Entry::Item {
            cmd: Cmd::Container(r.name.clone()),
            title: if lone_and_awake {
                format!("{}  {}", r.mark.glyph, r.name)
            } else {
                format!("{}  {}   ·   {state}", r.mark.glyph, r.name)
            },
            key: String::new(),
        });
    }
    if let Some(v) = &e.engine {
        out.push(Entry::Item {
            cmd: Cmd::Engine,
            title: machine::menu_line(v),
            key: String::new(),
        });
    }
    out
}

/// The menu with the Containers section in its place: after the stacks, before the separator that begins the
/// menu's own commands.
#[must_use]
pub fn splice(mut menu: Vec<Entry>, section: Vec<Entry>) -> Vec<Entry> {
    let at = menu
        .iter()
        .rposition(|e| *e == Entry::Separator)
        .unwrap_or(menu.len());
    menu.splice(at..at, section);
    menu
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
    use super::*;
    use crate::attention::Attention;
    use crate::containers::fixtures::{NOW, day};
    use crate::tray::{build, menu, text};
    use std::time::SystemTime;

    /// Storyboard app-14, left.
    #[test]
    fn the_menu_gains_a_containers_section_in_the_stacks_shape() {
        let section = entries(&day(), NOW);
        let base = menu(
            &build(&[], SystemTime::UNIX_EPOCH),
            &Attention::default(),
            &[],
            &|_| None,
        );
        let said = text(&splice(base, section.clone()));
        let lines: Vec<&str> = said
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        let at = lines.iter().position(|l| l.contains("Containers")).unwrap();
        assert!(
            lines[at + 1].contains("●  blog   ·   2 awake, 1 asleep"),
            "{said}"
        );
        assert!(lines[at + 2].ends_with("●  happy_kare"), "{said}");
        assert!(lines[at + 3].contains("Engine awake · 1.1 GB"), "{said}");
        assert!(
            lines[at + 4..].iter().any(|l| l.contains("Open doze")),
            "{said}"
        );
        assert!(matches!(&section[2], Entry::Item { cmd: Cmd::Container(n), .. } if n == "blog"));
        assert!(entries(&EngineState::default(), NOW).is_empty());
    }
}
