//! The adoption notice: the first time the app finds an engine that `dzc` installed and that
//! already holds things, it says once that Doze uses that same engine and restarted nothing. One engine per machine,
//! made visible once: a notice, not a question.
//!
//! What it is drawn from is real: the engine answered (its view and lists), the engine's own install record names
//! `dzc` among the front doors that installed it (`doze_containers_cli::engine_doors`), and where `docker` points
//! now. The app remembers that it looked, so the notice is never shown twice.

use doze_containers_view::docker::{Docker, Holder, Pointed};
use doze_containers_view::{container, format};

use super::sheets::{VERB_SHOW, kv};
use super::state::{EngineState, Reach};
use crate::act::{Button, Dialog, Span};

/// The front door whose install makes the engine one Doze found rather than one it made.
pub const DZC: &str = "dzc";

/// Whether the notice is for this engine: it answers, `dzc` installed it, and it holds something to find. Whether
/// the app showed it before is the caller's (its preferences).
#[must_use]
pub fn due(e: &EngineState, doors: &[String]) -> bool {
    e.reach == Reach::Connected
        && e.engine.is_some()
        && doors.iter().any(|d| d == DZC)
        && !(e.containers.is_empty() && e.images.is_empty() && e.volumes.is_empty())
}

/// Where `docker` points, as the notice's row says it.
fn points_at(d: &Docker) -> String {
    if d.cli.is_none() {
        return "no docker on your PATH".to_owned();
    }
    match d.pointed() {
        Pointed::Shell => "Doze, through DOCKER_HOST".to_owned(),
        Pointed::Context => "Doze, through the doze context".to_owned(),
        Pointed::DefaultSocket => format!("Doze, at {}", d.default_socket.path),
        Pointed::No => match d.default_socket.holder {
            Holder::None | Holder::Doze => "not Doze yet · Engine › Docker shows how".to_owned(),
            h => h.name().to_owned(),
        },
    }
}

/// The notice, as the engine holds things now; `docker` is what was found of Docker on this machine (its row is
/// left out until that was read).
#[must_use]
pub fn notice(e: &EngineState, docker: Option<&Docker>) -> Dialog {
    let version = e.engine.as_ref().map_or("", |v| v.version.as_str());
    let awake = e
        .containers
        .iter()
        .filter(|c| container::is_awake(c))
        .count();
    // Shared layers once: what the engine says it holds, else what each image holds alone.
    let images: u64 = e.disk.as_ref().map_or_else(
        || e.images.iter().map(|i| i.unique_bytes).sum(),
        |d| d.images_bytes,
    );
    let volumes = doze_containers_view::volumes::held(e.volumes.iter().map(|v| v.bytes));
    let count = |n: usize, b: u64| format!("{n} · {}", format::bytes(b));
    let mut rows = vec![
        kv(
            "Containers",
            format!("{} · {awake} awake", e.containers.len()),
            true,
        ),
        kv("Images", count(e.images.len(), images), true),
        kv("Volumes", format!("{} · {volumes}", e.volumes.len()), true),
    ];
    if let Some(d) = docker {
        rows.push(kv("docker points at", points_at(d), false));
    }
    Dialog {
        kind: "containers-adopted".to_owned(),
        needed: true,
        title: "Your containers are already here".to_owned(),
        sentence: vec![Span::plain(format!(
            "Doze found doze-containers {version} on this Mac and uses the same engine. Nothing was restarted."
        ))],
        rows,
        buttons: vec![Button::run("Show them", VERB_SHOW, &[]).primary(true)],
        foot: vec![
            "The dzc command keeps working. From now on Doze keeps the engine up to date."
                .to_owned(),
        ],
        ..Dialog::default()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::containers::fixtures::{day, day_one, docker_facts};

    fn connected(mut e: EngineState) -> EngineState {
        e.reach = Reach::Connected;
        e
    }

    #[test]
    fn the_notice_counts_what_the_engine_holds_and_says_where_docker_points() {
        let a = notice(&day(), Some(&docker_facts()));
        assert_eq!(a.rows[0].v, "5 · 4 awake");
        assert!(
            a.rows[1].v.starts_with("7 · ") && a.rows[1].v.ends_with(" GB"),
            "{:?}",
            a.rows[1]
        );
        let version = &day().known.engine.unwrap().version;
        assert!(
            a.sentence[0]
                .text
                .contains(&format!("doze-containers {version}"))
        );
        assert_eq!(a.buttons[0].verb, VERB_SHOW);
        // The board's row is real now: the fixture's docker is not pointed here, so it never says "the same socket".
        let docker = a.rows.iter().find(|r| r.k == "docker points at").unwrap();
        assert_eq!(docker.v, "not Doze yet · Engine › Docker shows how");
        assert!(
            notice(&day(), None)
                .rows
                .iter()
                .all(|r| r.k != "docker points at"),
            "not read yet: no row, rather than a guess"
        );
    }

    #[test]
    fn it_is_due_only_for_an_answering_engine_dzc_installed_that_holds_something() {
        let dzc = vec![DZC.to_owned()];
        let both = vec!["doze".to_owned(), DZC.to_owned()];
        assert!(due(&connected(day()), &dzc));
        assert!(due(&connected(day()), &both));
        assert!(
            !due(&connected(day()), &["doze".to_owned()]),
            "Doze installed it: nothing was found"
        );
        assert!(!due(&connected(day()), &[]), "no install record");
        let mut lost = day();
        lost.reach = Reach::Lost;
        assert!(!due(&lost, &dzc), "not answering now");
        let mut empty = connected(day_one());
        empty.images.clear();
        empty.volumes.clear();
        empty.containers.clear();
        assert!(!due(&empty, &dzc), "nothing to find");
    }
}
