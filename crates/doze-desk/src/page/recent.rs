//! "Recent · this run": doze's own events for an instance, as the page's two columns (the verb, the rest).

use super::Ink;
use super::parts::Recent;
use super::time::Zone;
use doze_display as words;

/// doze's own events for it, at most the last eight. A watched file is said as it is from the project's folder `dir`: the
/// column cuts the end of a long path, which is the file's name.
pub fn recent(events: &[words::Event], name: &str, dir: &str, zone: Zone) -> Vec<Recent> {
    let mut out: Vec<Recent> = events
        .iter()
        .filter(|e| e.instance == name)
        .map(|e| {
            let mut e = e.clone();
            e.cause = e.cause.from_folder(std::path::Path::new(dir));
            let said = words::sentence(&e);
            let (kind, rest) = head(&said);
            Recent {
                at: zone.clock(e.time),
                kind: kind.to_owned(),
                text: rest.to_owned(),
                ink: event_ink(kind),
            }
        })
        .collect();
    let extra = out.len().saturating_sub(8);
    out.drain(..extra);
    out
}

/// The sentence's verb and the rest, for the two columns: a verb of more than one word stays whole ("gave up", not
/// "gave" over "up restarting:", as Go split it), and an event with no detail drops its colon ("crashed", not "crashed:").
fn head(said: &str) -> (&str, &str) {
    let (kind, rest) = ["gave up", "went to sleep", "pinned awake"]
        .into_iter()
        .find_map(|h| said.strip_prefix(h).map(|r| (h, r)))
        .or_else(|| said.split_once(' '))
        .unwrap_or((said, ""));
    (
        kind.trim_end_matches(':'),
        rest.trim().trim_end_matches(':'),
    )
}

fn event_ink(kind: &str) -> Ink {
    match kind {
        "woke" => Ink::Accent,
        "ready" => Ink::Good,
        "idle" | "slept" | "went to sleep" => Ink::Warn,
        "crashed" | "failed" | "gave up" => Ink::Bad,
        _ => Ink::Dim,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_watched_file_is_said_from_the_projects_folder() {
        let e = words::Event {
            time: std::time::UNIX_EPOCH,
            kind: words::EventKind::parse("wake"),
            instance: "api".into(),
            cause: words::Cause::Watch("/code/shop/api/src/main.go".into()),
            took: std::time::Duration::ZERO,
            detail: String::new(),
        };
        let said = recent(&[e], "api", "/code/shop", Zone::UTC);
        assert!(said[0].text.contains("api/src/main.go"), "{said:?}");
        assert!(!said[0].text.contains("/code/shop"), "{said:?}");
    }
}
