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
    /// Where it really is, when `data` is a link: deleting takes the link, and never what it leads to.
    pub leads: Option<String>,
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

    /// What is said of a link that was deleted in place of the data; `None` when it is none.
    #[must_use]
    pub fn still_there(&self) -> Option<String> {
        let to = self.leads.as_ref()?;
        Some(format!(
            "the data is still in {to}, where {} led: delete it there, if nobody needs it",
            self.data
        ))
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
    if delete_data && let Some(to) = &kept.leads {
        out.push(Line::of(format!("would delete the link {data}")));
        out.push(Line::of(format!("would keep your data: {to}")).dim(rest));
    } else if delete_data {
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

/// The same on a Mac, where the engine is one person's and other programs of theirs may use it.
#[must_use]
pub fn users_untold(why: &str) -> Vec<Line> {
    vec![Line::of(format!(
        "Which other programs use this engine cannot be told: {why}. They would have no engine then."
    ))]
}

/// Deleting that engine's data: not before it can be told.
#[must_use]
pub fn data_untold(why: &str, inv: &Invocation) -> Problem {
    Problem::new(
        codes::ENGINE_REFUSED,
        format!("which other programs use this engine cannot be told: {why}: nothing removed"),
    )
    .note("its data may be theirs too")
    .fix(inv.cmd("uninstall"))
}

/// Deleting it while another program of the person's uses the engine: never, whatever was said.
#[must_use]
pub fn data_of_others(who: &[String], inv: &Invocation) -> Problem {
    let who = who.join(" and ");
    Problem::new(
        codes::ENGINE_REFUSED,
        format!("{who} may have images and volumes in this engine too: nothing removed"),
    )
    .note(format!("they go once {who} is off this computer"))
    .fix(inv.cmd("uninstall"))
}

/// Deleting it with `dzc` while Doze uses the engine. `home` is the doze home when that is not the person's own.
#[must_use]
pub fn data_of_doze(who: &str, home: Option<&str>, inv: &Invocation) -> Problem {
    let first = match home {
        None => "doze uninstall takes Doze off first".to_owned(),
        Some(home) => format!(
            "with DOZE_HOME={home}, doze uninstall --delete-data takes Doze's part of it away first"
        ),
    };
    Problem::new(
        codes::ENGINE_REFUSED,
        format!("{who} uses this engine, and its projects' data may be in it: nothing removed"),
    )
    .note(format!(
        "{first}; without --delete-data the engine goes and its data stays"
    ))
    .fix(inv.cmd("uninstall"))
}

/// Before that data is deleted with no Doze found: its projects are here, and what they kept in the engine goes.
#[must_use]
pub fn projects_left(home: &str) -> Line {
    Line::of(format!(
        "No Doze is found on this computer, but projects of it are in {home}: what they keep in this engine goes too."
    ))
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
    .note("it goes once nobody else is in the doze-containers group, and no other doze home has projects, and there is no dzc of its own")
    .fix(inv.cmd("uninstall"))
}

/// Before the data is deleted: what it is, and the word to type.
#[must_use]
pub fn delete_ask(kept: &Kept) -> (Vec<Line>, Line) {
    let data = &kept.data;
    let what = match &kept.leads {
        Some(to) => format!("will delete the link {data}; what it leads to, {to}, stays"),
        None => format!("will delete {data}: every image, volume and container's data"),
    };
    (
        vec![Line::of(what), Line::of("This cannot be undone.")],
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
            ..Kept::default()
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
        let mut kept = Kept {
            data: "/var/lib/doze-containers".into(),
            ..Kept::default()
        };
        let (lines, question) = delete_ask(&kept);
        assert!(
            lines[0]
                .plain()
                .starts_with("will delete /var/lib/doze-containers")
        );
        assert_eq!(question.plain(), "Type the word delete to go on: ");
        assert_eq!(kept.still_there(), None);
        // A link goes as a link, and where the data stays is said each time.
        kept.leads = Some("/big/dzc".into());
        let ask = delete_ask(&kept).0[0].plain();
        let preview = uninstall_preview(0, &kept, true, Os::Linux, &Invocation::dzc())[3].plain();
        for said in [ask, preview, kept.still_there().unwrap()] {
            assert!(said.contains("/big/dzc"), "{said}");
        }
        assert_eq!(
            delete_needs_typing(&Invocation::doze()).fix.as_deref(),
            Some("doze containers uninstall --delete-data -y --force")
        );
    }
}
