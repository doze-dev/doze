//! A container page's live tiles (the owner's addition 8): memory, CPU and processes from the meters sampled while
//! a window shows, each with the peak seen since the page opened. A sleeping container shows its last figures and
//! is never woken for them. There is no network tile: the engine sends no network bytes.

use doze_containers_view::format::bytes;

use super::state::EngineState;

/// The peaks seen since a container's page opened.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Peaks {
    /// Whose.
    pub id: String,
    /// The most memory seen, in bytes.
    pub memory: u64,
    /// The most CPU seen, in percent of one CPU.
    pub cpu: f64,
    /// The most processes seen.
    pub pids: u32,
}

impl Peaks {
    /// Takes in the latest sample of the container `name`; a new container starts the peaks again.
    pub fn observe(&mut self, e: &EngineState, name: &str) {
        let Some(c) = e.containers.iter().find(|c| c.name == name) else {
            return;
        };
        if self.id != c.id {
            *self = Peaks {
                id: c.id.clone(),
                ..Peaks::default()
            };
        }
        if let Some(m) = e.meters.iter().find(|m| m.id == c.id) {
            self.memory = self.memory.max(m.memory_bytes);
            self.cpu = self.cpu.max(m.cpu_percent.unwrap_or(0.));
            self.pids = self.pids.max(m.pids);
        }
    }
}

/// One tile: `Memory`, `11 MB`, `peak 12.8 MB`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tile {
    /// Its name.
    pub k: &'static str,
    /// The figure now, or the last one.
    pub now: String,
    /// The peak since the page opened; empty when there is nothing beyond now.
    pub peak: String,
}

fn percent(p: f64) -> String {
    if p < 10. {
        format!("{p:.1}%")
    } else {
        format!("{p:.0}%")
    }
}

/// The tiles of the container `name`; nothing before its first sample.
#[must_use]
pub fn tiles(e: &EngineState, name: &str, peaks: &Peaks) -> Vec<Tile> {
    let Some(c) = e.containers.iter().find(|c| c.name == name) else {
        return Vec::new();
    };
    let Some(m) = e.meters.iter().find(|m| m.id == c.id) else {
        return Vec::new();
    };
    let ours = peaks.id == c.id;
    let peak = |show: bool, s: String| {
        if ours && show {
            format!("peak {s}")
        } else {
            String::new()
        }
    };
    let cpu = m.cpu_percent.unwrap_or(0.);
    vec![
        Tile {
            k: "Memory",
            now: bytes(m.memory_bytes),
            peak: peak(peaks.memory > m.memory_bytes, bytes(peaks.memory)),
        },
        Tile {
            k: "CPU",
            now: m.cpu_percent.map_or_else(|| "-".to_owned(), percent),
            peak: peak(peaks.cpu > cpu, percent(peaks.cpu)),
        },
        Tile {
            k: "Processes",
            now: m.pids.to_string(),
            peak: peak(peaks.pids > m.pids, peaks.pids.to_string()),
        },
    ]
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::containers::fixtures::day;
    use doze_containers_client::control::ContainerStatsView;

    fn sample(e: &mut EngineState, mb: u64, cpu: f64, pids: u32) {
        let id = e
            .containers
            .iter()
            .find(|c| c.name == "happy_kare")
            .unwrap()
            .id
            .clone();
        e.meters.retain(|m| m.id != id);
        e.meters.push(ContainerStatsView {
            id,
            memory_bytes: mb << 20,
            cpu_usec: 0,
            cpu_percent: Some(cpu),
            pids,
            net_rx_bytes: None,
            net_tx_bytes: None,
        });
    }

    #[test]
    fn each_tile_says_now_and_the_peak_since_the_page_opened() {
        let mut e = day();
        let mut p = Peaks::default();
        sample(&mut e, 13, 9.0, 5);
        p.observe(&e, "happy_kare");
        sample(&mut e, 11, 3.2, 4);
        p.observe(&e, "happy_kare");
        let said: Vec<(&str, String, String)> = tiles(&e, "happy_kare", &p)
            .into_iter()
            .map(|t| (t.k, t.now, t.peak))
            .collect();
        assert_eq!(
            said,
            [
                ("Memory", "11 MB".into(), "peak 13 MB".into()),
                ("CPU", "3.2%".into(), "peak 9.0%".into()),
                ("Processes", "4".into(), "peak 5".into()),
            ]
        );
    }

    #[test]
    fn no_sample_no_tiles_and_a_new_page_starts_its_peaks_again() {
        let mut e = day();
        e.meters.clear();
        assert!(tiles(&e, "happy_kare", &Peaks::default()).is_empty());
        let mut p = Peaks {
            id: "someone else".into(),
            memory: 1 << 30,
            ..Peaks::default()
        };
        p.observe(&e, "happy_kare");
        assert_eq!(p.memory, 0, "no sample yet");
        e = day();
        p.observe(&e, "happy_kare");
        assert_eq!(p.memory, 9 << 20);
    }
}
