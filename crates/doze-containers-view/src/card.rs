//! The card `run -d` ends with on a terminal: how to reach what was just started, when it sleeps and what to type
//! next, in a frame.

use crate::format::span;
use crate::invocation::Invocation;
use crate::text::Line;
use doze_containers_proto::control::{ContainerView, Sleep};

/// The column the rows' words start in: `connect` and two blanks.
const KEY: usize = 9;

/// The card of `c`, in at most `width` columns; `None` where a line of it would not fit, and the one-line hint says
/// what to do instead.
#[must_use]
pub fn ran_card(
    c: &ContainerView,
    fronted: bool,
    inv: &Invocation,
    width: usize,
) -> Option<Vec<Line>> {
    let mut rows: Vec<(&str, Line)> = Vec::new();
    if let Some(connect) =
        crate::address::of(c, fronted).and_then(|a| crate::address::connect(c, &a))
    {
        rows.push(("connect", Line::new().cool(connect)));
    }
    rows.push((
        "sleeps",
        match c.sleep {
            Sleep::After(secs) => Line::of(format!(
                "after {} idle; a connection wakes it",
                span(u64::from(secs) * 1000)
            )),
            Sleep::Never => Line::of("never"),
            Sleep::Default => Line::of("not by itself"),
        },
    ));
    rows.push((
        "logs",
        Line::new().cool(inv.cmd(&format!("logs -f {}", c.name))),
    ));
    rows.push((
        "stop",
        Line::new().cool(inv.cmd(&format!("stop {}", c.name))),
    ));
    let title = c.name.chars().count();
    let inner = rows
        .iter()
        .map(|(_, l)| KEY + l.width())
        .chain([title + 2])
        .max()
        .unwrap_or(0);
    // The frame's sides, a blank inside each, and the two the block is indented by.
    if inner + 6 > width {
        return None;
    }
    let top = "─".repeat(inner.saturating_sub(title + 1));
    let mut card = vec![
        Line::new()
            .dim("╭─ ")
            .bright(c.name.clone())
            .dim(format!(" {top}╮")),
    ];
    for (key, value) in rows {
        let pad = inner.saturating_sub(KEY + value.width());
        let line = Line::new()
            .dim(format!("│ {key:<KEY$}"))
            .then(value)
            .dim(format!("{} │", " ".repeat(pad)));
        card.push(line);
    }
    card.push(Line::new().dim(format!("╰{}╯", "─".repeat(inner + 2))));
    Some(card)
}

#[cfg(test)]
mod tests {
    use super::*;
    use doze_containers_proto::control::ContainerPhase;
    use doze_runspec::{HostPort, PortMapping, Protocol};

    fn web() -> ContainerView {
        ContainerView {
            sleep: Sleep::After(120),
            ..crate::container::tests::container("web", ContainerPhase::Running)
        }
    }

    #[test]
    fn every_line_of_the_card_is_as_wide_as_the_rest_and_a_narrow_window_has_none() {
        let card = ran_card(&web(), false, &Invocation::DZC, 80).expect("it fits");
        let widths: Vec<usize> = card.iter().map(Line::width).collect();
        assert!(widths.iter().all(|w| *w == widths[0]), "{widths:?}");
        let said: Vec<String> = card.iter().map(Line::plain).collect();
        assert!(
            said[1].contains("sleeps   after 2m idle; a connection wakes it"),
            "{said:?}"
        );
        assert!(said[2].contains("dzc logs -f web"), "{said:?}");
        assert_eq!(ran_card(&web(), false, &Invocation::DZC, 30), None);
    }
}    #[test]
    fn a_web_container_is_opened_and_a_database_connected_to() {
        for (image, port, row) in [
            ("nginx:alpine", 80, "open     http://localhost:38099"),
            ("postgres:17", 5432, "connect  psql -h localhost -p 38099"),
        ] {
            let mut c = web();
            c.image = image.into();
            c.request.ports.push(PortMapping {
                host_ip: None,
                host_port: HostPort::Fixed(38099),
                container_port: port,
                protocol: Protocol::Tcp,
            });
            let card = ran_card(&c, false, &Invocation::DZC, 90).expect("it fits");
            let said: Vec<String> = card.iter().map(Line::plain).collect();
            assert!(said.iter().any(|l| l.contains(row)), "{said:?}");
        }
    }

    #[test]
    fn every_line_of_the_card_is_as_wide_as_the_rest_and_a_narrow_window_has_none() {
        let card = ran_card(&web(), false, &Invocation::DZC, 80).expect("it fits");
        let widths: Vec<usize> = card.iter().map(Line::width).collect();
        assert!(widths.iter().all(|w| *w == widths[0]), "{widths:?}");
        let said: Vec<String> = card.iter().map(Line::plain).collect();
        assert!(
            said[1].contains("sleeps   after 2m idle; a connection wakes it"),
            "{said:?}"
        );
        assert!(said[2].contains("dzc logs -f web"), "{said:?}");
        assert_eq!(ran_card(&web(), false, &Invocation::DZC, 30), None);
    }
}
