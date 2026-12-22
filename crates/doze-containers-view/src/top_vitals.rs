//! A container's vitals in the live view: what each graph is called and what it says in words, at more than one
//! length, so that a narrow panel says the figure and leaves out the rest. A figure that is not known is said to be
//! so (the first sample has no CPU yet, a container with no network of its own has no traffic); a container that
//! does not run has no vitals, and that is said instead of a row of zeros.

use crate::format::bytes;
use crate::text::Line;
use doze_containers_proto::control::ContainerPhase;

/// What stands before the one line that takes the place of the graphs.
const VITALS: &str = "Vitals";

/// What a figure says until a second sample gives it something to compare with.
const SOON: &str = "after the next sample";

/// One figure followed over time: its name, and what it is now in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vital {
    /// `Memory`, `CPU`, `Network`, `Processes`.
    pub name: &'static str,
    /// Its name where the whole one leaves no room for the figure (`Net`); the same name when it has no shorter.
    pub short: &'static str,
    /// What it is now, the longest wording first and the shortest last (`60 MB, at most 96 MB`, `60 MB`).
    pub said: Vec<String>,
}

impl Vital {
    fn of(name: &'static str, said: &[String]) -> Vital {
        Vital {
            name,
            short: name,
            said: said.to_vec(),
        }
    }

    /// The line over its graph in `width` columns: its name, then the longest wording that fits, under its short
    /// name when none fits under the whole one. The shortest is cut when even that does not fit.
    #[must_use]
    pub fn title(&self, width: usize) -> Line {
        let fits =
            |name: &str, said: &str| name.chars().count() + 2 + said.chars().count() <= width;
        let found = [self.name, self.short].into_iter().find_map(|name| {
            let said = self.said.iter().find(|said| fits(name, said))?;
            Some((name, said.as_str()))
        });
        let shortest = self.said.last().map(String::as_str).unwrap_or_default();
        let (name, said) = found.unwrap_or((self.short, shortest));
        Line::new().bright(name).dim(format!("  {said}")).cut(width)
    }

    /// The figure with its name, as short as both are said: `CPU 2.1%`.
    #[must_use]
    pub fn brief(&self) -> String {
        let said = self.said.last().map(String::as_str).unwrap_or_default();
        format!("{} {said}", self.short)
    }
}

/// Memory held now, and the most the view has seen it hold.
#[must_use]
pub fn memory(now: u64, most: u64) -> Vital {
    let now = bytes(now);
    Vital::of(
        "Memory",
        &[format!("{now}, at most {}", bytes(most)), now.clone()],
    )
}

/// CPU now and the most the view has seen, in percent of one CPU (two busy CPUs are 200%). `None`: the first
/// sample, which has nothing before it to measure from.
#[must_use]
pub fn cpu(now: Option<f64>, most: f64) -> Vital {
    let Some(now) = now else {
        return Vital::of("CPU", &[SOON.to_owned()]);
    };
    let now = format!("{now:.1}%");
    Vital::of(
        "CPU",
        &[
            format!("{now} of one CPU, at most {most:.1}%"),
            format!("{now}, at most {most:.1}%"),
            now.clone(),
        ],
    )
}

/// What a container's network counters tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// The engine counts nothing for it: it has no network of its own (the host's, or none).
    None,
    /// Counted once: a rate needs a second sample.
    Soon,
    /// Bytes a second received and sent, between the last two samples.
    Rate {
        /// Received.
        rx: u64,
        /// Sent.
        tx: u64,
    },
}

/// Bytes a second: `1.2 KB/s`.
#[must_use]
pub fn rate(bytes_a_second: u64) -> String {
    format!("{}/s", bytes(bytes_a_second))
}

/// The network's traffic now.
#[must_use]
pub fn network(flow: Flow) -> Vital {
    let said = match flow {
        Flow::None => vec!["none of its own".to_owned()],
        Flow::Soon => vec![SOON.to_owned()],
        Flow::Rate { rx, tx } => vec![
            format!("{} in · {} out", rate(rx), rate(tx)),
            format!("↓ {} ↑ {}", rate(rx), rate(tx)),
        ],
    };
    Vital {
        short: "Net",
        ..Vital::of("Network", &said)
    }
}

/// The processes in it now, and the most the view has seen.
#[must_use]
pub fn processes(now: u32, most: u32) -> Vital {
    Vital::of(
        "Processes",
        &[format!("{now}, at most {most}"), now.to_string()],
    )
}

/// What is said in place of the graphs of a container that does not run: nothing is measured, so nothing is drawn.
/// Nothing for one that runs.
#[must_use]
pub fn unmeasured(phase: ContainerPhase) -> Option<Line> {
    let why = match phase {
        ContainerPhase::Asleep => "asleep, so nothing is measured",
        ContainerPhase::Exited | ContainerPhase::Created => "stopped, so nothing is measured",
        ContainerPhase::Running | ContainerPhase::Waking | ContainerPhase::Dozing => return None,
    };
    Some(Line::new().bright(VITALS).dim(format!("  {why}")))
}

/// What is said of a container that runs before its first sample has come.
#[must_use]
pub fn waiting() -> Line {
    Line::new()
        .bright(VITALS)
        .dim("  waiting for the first sample")
}

/// The figures a panel has no room to graph, on one line of `width` columns: `CPU 2.1% · Processes 12`.
#[must_use]
pub fn also(rest: &[Vital], width: usize) -> Line {
    let said: Vec<String> = rest.iter().map(Vital::brief).collect();
    Line::new().dim(said.join(" · ")).cut(width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_figure_is_said_as_long_as_its_room_allows() {
        let m = memory(60 << 20, 96 << 20);
        assert_eq!(m.title(40).plain(), "Memory  60 MB, at most 96 MB");
        assert_eq!(m.title(20).plain(), "Memory  60 MB");
        assert_eq!(m.title(10).plain(), "Memory  6…");
        assert_eq!(m.brief(), "Memory 60 MB");
        let c = cpu(Some(2.14), 180.0);
        assert_eq!(c.title(60).plain(), "CPU  2.1% of one CPU, at most 180.0%");
        assert_eq!(c.title(28).plain(), "CPU  2.1%, at most 180.0%");
        assert_eq!(c.title(12).plain(), "CPU  2.1%");
        assert_eq!(
            processes(12, 14).title(30).plain(),
            "Processes  12, at most 14"
        );
    }

    #[test]
    fn what_is_not_known_is_said_and_never_a_zero() {
        assert_eq!(cpu(None, 0.0).brief(), "CPU after the next sample");
        assert_eq!(network(Flow::None).brief(), "Net none of its own");
        assert_eq!(network(Flow::Soon).brief(), "Net after the next sample");
        assert_eq!(
            network(Flow::Soon).title(27).plain(),
            "Net  after the next sample"
        );
        let flowing = network(Flow::Rate { rx: 1229, tx: 300 });
        assert_eq!(
            flowing.title(40).plain(),
            "Network  1.2 KB/s in · 300 B/s out"
        );
        assert_eq!(flowing.title(30).plain(), "Network  ↓ 1.2 KB/s ↑ 300 B/s");
        assert_eq!(flowing.title(27).plain(), "Net  ↓ 1.2 KB/s ↑ 300 B/s");
        assert_eq!(flowing.title(12).plain(), "Net  ↓ 1.2 …");
        let asleep = unmeasured(ContainerPhase::Asleep).map(|l| l.plain());
        assert_eq!(
            asleep.as_deref(),
            Some("Vitals  asleep, so nothing is measured")
        );
        let off = unmeasured(ContainerPhase::Exited).map(|l| l.plain());
        assert_eq!(
            off.as_deref(),
            Some("Vitals  stopped, so nothing is measured")
        );
        assert_eq!(unmeasured(ContainerPhase::Running), None);
    }

    #[test]
    fn the_figures_without_a_graph_share_one_line_that_is_cut() {
        let rest = [cpu(Some(2.14), 9.0), processes(12, 14)];
        assert_eq!(also(&rest, 40).plain(), "CPU 2.1% · Processes 12");
        assert_eq!(also(&rest, 12).plain(), "CPU 2.1% · …");
    }
}
