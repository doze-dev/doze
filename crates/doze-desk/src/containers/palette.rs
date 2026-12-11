//! ⌘K for containers (storyboard app-13): each container's commands and the engine's as palette rows, so that a
//! container answers the verbs a module does. The right column is the terminal's way, which for a container is
//! docker's own command.

use doze_containers_view::commands::{self, Command, What};
use doze_containers_view::{Invocation, Tone, container};

use super::ask::{Ask, KEY};
use super::home::dot;
use super::state::EngineState;
use crate::palette::{DoKind, Doing, Row};

fn doing(c: &Command) -> Doing {
    let engine = |ask: Ask| Doing {
        kind: DoKind::Engine,
        stack_key: KEY.to_owned(),
        verb: ask.word().to_owned(),
        target: c.target.clone(),
        ask: c.asks,
        ..Doing::default()
    };
    let page = |page: &str| Doing {
        kind: DoKind::Page,
        stack_key: KEY.to_owned(),
        page: page.to_owned(),
        target: c.target.clone(),
        ..Doing::default()
    };
    match &c.what {
        What::Wake | What::Start => engine(Ask::Start),
        What::Sleep => engine(Ask::Sleep),
        What::Stop => engine(Ask::Stop),
        What::WakeEngine => engine(Ask::WakeEngine),
        What::SleepEngine => engine(Ask::SleepEngine),
        What::Open => page("container"),
        What::Logs => page("logs"),
        What::Shell => page("shell"),
        // Its page, with the Remove… dialog over it (`remove::stack_remove`).
        What::Remove => page("remove"),
        What::CopyAddress(a) => Doing {
            kind: DoKind::Copy,
            stack_key: KEY.to_owned(),
            text: a.clone(),
            target: c.target.clone(),
            ..Doing::default()
        },
    }
}

fn row(c: &Command, tone: Tone) -> Row {
    let open = c.what == What::Open;
    Row {
        glyph: if open { "dot" } else { c.glyph },
        tone: if open { dot(tone) } else { "dim" },
        label: c.label.clone(),
        note: c.note.clone(),
        key: if c.asks {
            "⏎ asks first".to_owned()
        } else {
            String::new()
        },
        cli: c.cli.clone(),
        doing: doing(c),
        also: "container docker",
        ..Row::default()
    }
}

/// The palette's rows for containers: every container's commands, then the engine's. The palette filters them
/// by what was typed, as it does its own (`palette::Ask::extra`).
#[must_use]
pub fn rows(e: &EngineState) -> Vec<Row> {
    let mut out: Vec<Row> = e
        .containers
        .iter()
        .flat_map(|c| {
            let tone = container::mark(c).tone;
            let off = e.stack_off.contains(&c.name);
            commands::of_container(c, e.engine.as_ref(), &Invocation::DOZE, (e.fronted, off))
                .into_iter()
                .map(move |cmd| {
                    let mut r = row(&cmd, tone);
                    if cmd.what == What::Open {
                        // A port typed finds the container it reaches: its own at its name, or published here.
                        r.ports = doze_containers_view::address::own_ports(c);
                        r.ports
                            .extend(container::ports(c).iter().filter_map(|p| p.host));
                        r.ports.sort_unstable();
                        r.ports.dedup();
                    }
                    r
                })
        })
        .collect();
    out.extend(
        e.engine
            .as_ref()
            .and_then(|v| commands::of_engine(v, &Invocation::DOZE))
            .map(|c| row(&c, Tone::Dim)),
    );
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
    use super::*;
    use crate::containers::fixtures::day;
    use crate::palette::filter_rows;

    /// Storyboard app-13. The board types "logs db": each word typed starts a word of the label, and a part of a
    /// name (`db` in `blog-db-1`) counts as a word.
    #[test]
    fn a_container_is_found_by_a_part_of_its_name() {
        let all = rows(&day());
        let db = filter_rows(all.clone(), "logs db");
        assert_eq!(db[0].label, "Logs of blog-db-1");
        let mut by_part: Vec<String> = filter_rows(all.clone(), "db")
            .into_iter()
            .map(|r| r.label)
            .collect();
        by_part.sort();
        assert_eq!(
            by_part,
            [
                "Copy the address of blog-db-1",
                "Logs of blog-db-1",
                "Open blog-db-1",
                "Shell in blog-db-1",
                "Wake blog-db-1"
            ]
        );
        // Typed as a verb, the way board 13 types it, the container answers first.
        let asked = crate::palette::Ask {
            current: "",
            inst: "",
            scope: None,
            recent: &[],
            cmds: &[],
            query: "logs db",
            now: std::time::UNIX_EPOCH,
            extra: &all,
        };
        let p = crate::palette::palette(&[], &asked);
        assert_eq!(p.sections[0].rows[0].label, "Logs of blog-db-1");
    }

    #[test]
    fn a_container_is_found_by_the_verbs_a_module_answers() {
        let all = rows(&day());
        let logs = filter_rows(all.clone(), "logs blog-db");
        assert_eq!(logs[0].label, "Logs of blog-db-1");
        assert_eq!(logs[0].note, "container · blog · asleep");
        assert_eq!(logs[0].cli, "doze containers logs blog-db-1");
        assert_eq!(
            (
                logs[0].doing.kind,
                logs[0].doing.page.as_str(),
                logs[0].doing.target.as_str()
            ),
            (DoKind::Page, "logs", "blog-db-1")
        );
        let wake = filter_rows(all.clone(), "wake blog-db").remove(0);
        assert_eq!(
            (wake.label.as_str(), wake.note.as_str()),
            ("Wake blog-db-1", "usually 0.7 s")
        );
        assert_eq!(
            (
                wake.doing.kind,
                wake.doing.verb.as_str(),
                wake.doing.stack_key.as_str()
            ),
            (DoKind::Engine, "start", KEY)
        );
        let sleep = filter_rows(all.clone(), "sleep the containers engine").remove(0);
        assert_eq!(
            (
                sleep.note.as_str(),
                sleep.cli.as_str(),
                sleep.key.as_str(),
                sleep.doing.ask
            ),
            (
                "stops 4 containers",
                "doze containers sleep",
                "⏎ asks first",
                true
            )
        );
        let copy = filter_rows(all.clone(), "copy the address of blog-db").remove(0);
        assert_eq!(
            (copy.doing.kind, copy.doing.text.as_str()),
            (DoKind::Copy, "db.blog.containers.doze:5432")
        );
        let by_port = filter_rows(all.clone(), "5432");
        assert_eq!(by_port.len(), 1, "a port finds what publishes it");
        assert_eq!(by_port[0].label, "Open blog-db-1");
        let open = filter_rows(all, "open happy").remove(0);
        assert_eq!((open.glyph, open.tone), ("dot", "g"));
        assert!(rows(&EngineState::default()).is_empty());
    }

    /// "Remove post-mail…" opens post-mail's page with its Remove… dialog over it; the person's own have no such row.
    #[test]
    fn a_stacks_container_is_removed_through_its_dialog() {
        let mut e = day();
        e.containers
            .push(crate::containers::fixtures::stack::post_mail(false).unwrap());
        let all = rows(&e);
        let r = filter_rows(all.clone(), "remove post-mail").remove(0);
        assert_eq!(
            (
                r.label.as_str(),
                r.key.as_str(),
                r.cli.as_str(),
                r.doing.kind,
                r.doing.page.as_str(),
                r.doing.target.as_str()
            ),
            (
                "Remove post-mail…",
                "⏎ asks first",
                "doze containers rm post-mail",
                DoKind::Page,
                "remove",
                "post-mail"
            )
        );
        // The day's stacks' containers (market's search, post's mail) have one; blog's (Compose) and happy_kare don't.
        let removes: Vec<&str> = all
            .iter()
            .filter(|r| r.label.starts_with("Remove "))
            .map(|r| r.label.as_str())
            .collect();
        assert_eq!(removes, ["Remove search…", "Remove post-mail…"]);
    }
}
