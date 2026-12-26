//! Leaving (`uninstall`): what would go, what stays, and the two questions. It says what it leaves behind, and it
//! never deletes data unless asked in so many words.

use crate::format::{bytes, count};
use crate::invocation::{Invocation, Os};
use crate::problem::{Problem, codes};
use crate::text::Line;

/// The word typed before the engine's data is deleted.
pub const DELETE_WORD: &str = "delete";

/// The engine's data, as far as it is known.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Kept {
    /// Where it is.
    pub data: String,
    /// What it holds in all, when the engine answered.
    pub bytes: Option<u64>,
    /// Images in it.
    pub images: Option<usize>,
    /// Volumes in it.
    pub volumes: Option<usize>,
}

impl Kept {
    /// `/var/lib/doze-containers · 14 GB · 14 images, 4 volumes`, with what is known.
    fn said(&self) -> (String, String) {
        let mut rest = String::new();
        if let Some(b) = self.bytes {
            rest.push_str(&format!(" · {}", bytes(b)));
        }
        if let (Some(i), Some(v)) = (self.images, self.volumes) {
            rest.push_str(&format!(
                " · {}, {}",
                count(i, "image", "images"),
                count(v, "volume", "volumes")
            ));
        }
        (self.data.clone(), rest)
    }
}

/// `uninstall --dry-run`: what would stop, what would go, what would stay.
#[must_use]
pub fn uninstall_preview(
    awake: usize,
    kept: &Kept,
    delete_data: bool,
    os: Os,
    inv: &Invocation,
) -> Vec<Line> {
    let activation = match os {
        Os::Mac => "login item",
        Os::Linux => "systemd units",
    };
    let (data, rest) = kept.said();
    let mut out = vec![
        Line::of("would stop the engine").dim(format!(
            " ({} awake)",
            count(awake, "container", "containers")
        )),
        Line::of(format!(
            "would remove the engine's files and its {activation}"
        )),
    ];
    if delete_data {
        out.push(Line::of(format!("would delete your data: {data}")).dim(rest));
    } else {
        out.push(Line::of(format!("would keep your data: {data}")).dim(rest));
        out.push(Line::of("to delete the data too: ").cool(inv.cmd("uninstall --delete-data")));
    }
    out.push(Line::of("nothing removed"));
    out
}

/// Before uninstalling while containers are awake: what is said, and the question.
#[must_use]
pub fn stop_ask(awake: &[String]) -> (Vec<Line>, String) {
    let them = if awake.len() == 1 { "it" } else { "them" };
    (
        vec![
            Line::of(format!(
                "{} awake: {}",
                count(awake.len(), "container is", "containers are"),
                awake.join(", ")
            )),
            Line::of(format!("Uninstalling stops {them}.")),
        ],
        "Go on?".to_owned(),
    )
}

/// The same with no one to ask: exit 9, naming the flag.
#[must_use]
pub fn containers_awake(awake: usize, inv: &Invocation) -> Problem {
    let them = if awake == 1 { "it" } else { "them" };
    Problem::new(
        codes::CONTAINERS_RUNNING,
        format!(
            "{} awake; uninstalling would stop {them}",
            count(awake, "container is", "containers are")
        ),
    )
    .fix(inv.cmd("uninstall --force"))
}

/// Who else uses an engine that serves the whole computer, and what its removal does to them.
#[must_use]
pub fn others_use_it(who: &[String], untold: Option<&str>) -> Vec<Line> {
    let mut out = Vec::new();
    if !who.is_empty() {
        out.push(Line::of(format!(
            "This engine is the whole computer's: {} {} it too. Their containers stop, and they have no engine then.",
            who.join(", "),
            if who.len() == 1 { "uses" } else { "use" }
        )));
    }
    if let Some(why) = untold {
        out.push(Line::of(format!(
            "This engine is the whole computer's, and who else uses it cannot be told: {why}. Their containers would stop."
        )));
    }
    out
}

/// Taking an engine from other people without a question that names them: exit 9, naming the flag.
#[must_use]
pub fn others_need_force(shared: &[Line], inv: &Invocation) -> Problem {
    let said: Vec<String> = shared.iter().map(Line::plain).collect();
    Problem::new(codes::NEEDS_YES, said.join(" ")).fix(inv.cmd("uninstall -y --force"))
}

/// Deleting the data of an engine that others use, or may use: never, whatever was said.
#[must_use]
pub fn not_yours_alone(who: &[String], untold: Option<&str>, inv: &Invocation) -> Problem {
    let why = match untold {
        Some(why) if who.is_empty() => format!("who else uses it cannot be told: {why}"),
        _ => format!("{} may have data in it too", who.join(", ")),
    };
    Problem::new(
        codes::ENGINE_REFUSED,
        format!("the engine's data is the whole computer's, and {why}: nothing removed"),
    )
    .note("it goes once nobody else is in the doze-containers group")
    .fix(inv.cmd("uninstall"))
}

/// Before the data is deleted: what it is, and the word to type.
#[must_use]
pub fn delete_ask(data: &str) -> (Vec<Line>, Line) {
    (
        vec![
            Line::of(format!(
                "will delete {data}: every image, volume and container's data"
            )),
            Line::of("This cannot be undone."),
        ],
        Line::of("Type the word ")
            .bright(DELETE_WORD)
            .text(" to go on: "),
    )
}

/// Deleting the data with no one to ask.
#[must_use]
pub fn delete_needs_typing(inv: &Invocation) -> Problem {
    Problem::new(
        codes::NEEDS_YES,
        format!("deleting the engine's data needs the word {DELETE_WORD} typed at a terminal"),
    )
    .fix(inv.cmd("uninstall --delete-data -y --force"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Board cli-16, as Linux has it (systemd units where a Mac has a login item).
    #[test]
    fn the_dry_run_says_what_stays() {
        let kept = Kept {
            data: "/var/lib/doze-containers".into(),
            bytes: Some(15_032_385_536),
            images: Some(14),
            volumes: Some(4),
        };
        let said: Vec<String> = uninstall_preview(0, &kept, false, Os::Linux, &Invocation::dzc())
            .iter()
            .map(Line::plain)
            .collect();
        assert_eq!(
            said,
            [
                "would stop the engine (0 containers awake)",
                "would remove the engine's files and its systemd units",
                "would keep your data: /var/lib/doze-containers · 14 GB · 14 images, 4 volumes",
                "to delete the data too: dzc uninstall --delete-data",
                "nothing removed",
            ]
        );
        let mac = uninstall_preview(2, &Kept::default(), true, Os::Mac, &Invocation::doze());
        assert_eq!(mac[0].plain(), "would stop the engine (2 containers awake)");
        assert_eq!(
            mac[1].plain(),
            "would remove the engine's files and its login item"
        );
        assert_eq!(mac[2].plain(), "would delete your data: ");
        assert_eq!(mac.len(), 4);
    }

    #[test]
    fn leaving_asks_before_it_stops_or_deletes() {
        let (lines, question) = stop_ask(&["pg".to_owned()]);
        assert_eq!(lines[0].plain(), "1 container is awake: pg");
        assert_eq!(lines[1].plain(), "Uninstalling stops it.");
        assert_eq!(question, "Go on?");
        let p = containers_awake(2, &Invocation::dzc());
        assert_eq!(
            (p.code.exit, p.fix.as_deref()),
            (9, Some("dzc uninstall --force"))
        );
        let (lines, question) = delete_ask("/var/lib/doze-containers");
        assert!(
            lines[0]
                .plain()
                .starts_with("will delete /var/lib/doze-containers")
        );
        assert_eq!(question.plain(), "Type the word delete to go on: ");
        assert_eq!(
            delete_needs_typing(&Invocation::doze()).fix.as_deref(),
            Some("doze containers uninstall --delete-data -y --force")
        );
    }
}
