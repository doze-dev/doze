//! A size's scale: the stops a slider, or `[` and `]`, moves the memory ceiling and the CPU count through. Memory
//! goes a gigabyte at a time (half of one on a small machine) from what the VM starts with to the machine's own;
//! CPUs go a core at a time, and the last stop is every core. The engine checks every value asked of it; this
//! only says which ones a surface offers.

use crate::Line;
use crate::settings::{self, Change};
use doze_containers_proto::control::SettingsView;

/// The least memory offered: what the engine's VM starts with, below which the engine refuses.
const LEAST_MB: u32 = 2048;
/// A machine with this much memory or less is offered half gigabytes.
const SMALL_MB: u32 = 8192;
/// How many cells the terminal's bar is drawn in.
const BAR: u32 = 24;

/// The stops of one size, and where it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scale {
    /// It is the memory ceiling (in MiB); otherwise the CPU count.
    pub memory: bool,
    /// The first stop.
    pub lo: u32,
    /// The last stop.
    pub hi: u32,
    /// From one stop to the next.
    pub step: u32,
    /// What is kept, or what the engine chose when it decides.
    pub at: u32,
    /// The engine decides (`auto`, `all`).
    pub own: bool,
}

/// The scale of the size row `label`; none for a row that is typed, on a host where sizes cannot be set, and on
/// a machine too small to have two stops.
#[must_use]
pub fn scale(label: &str, v: &SettingsView) -> Option<Scale> {
    let scale = match label {
        "Memory" if v.sized => {
            let step = if v.memory_host_mb <= SMALL_MB {
                512
            } else {
                1024
            };
            Scale {
                memory: true,
                lo: LEAST_MB,
                hi: v.memory_host_mb / step * step,
                step,
                at: v.memory_mb.unwrap_or(v.memory_auto_mb),
                own: v.memory_mb.is_none(),
            }
        }
        "CPUs" if v.sized => Scale {
            memory: false,
            lo: 1,
            hi: v.cpus_host,
            step: 1,
            at: v.cpus.unwrap_or(v.cpus_host),
            own: v.cpus.is_none(),
        },
        _ => return None,
    };
    (scale.hi > scale.lo).then_some(scale)
}

impl Scale {
    /// How many steps it has: its stops are `0..=steps()`.
    #[must_use]
    pub fn steps(&self) -> u32 {
        (self.hi - self.lo) / self.step
    }

    /// The stop nearest where it stands (a size typed elsewhere may be between two).
    #[must_use]
    pub fn stop(&self) -> u32 {
        let from = self.at.clamp(self.lo, self.hi) - self.lo;
        (from + self.step / 2) / self.step
    }

    /// The size at `stop`.
    #[must_use]
    pub fn value(&self, stop: u32) -> u32 {
        self.lo + stop.min(self.steps()) * self.step
    }

    /// The size at `stop`, in the row's own words: `up to 6 GB`, `4 of 8 cores`.
    #[must_use]
    pub fn said(&self, stop: u32) -> String {
        let value = self.value(stop);
        if self.memory {
            settings::memory_said(value)
        } else {
            settings::cpus_said((value < self.hi).then_some(value), self.hi)
        }
    }

    /// The size at `stop`, short: `6 GB`, `4`. The ends of a slider say these.
    #[must_use]
    pub fn word(&self, stop: u32) -> String {
        let value = self.value(stop);
        if self.memory {
            settings::size(value)
        } else {
            value.to_string()
        }
    }

    /// What moving to `stop` asks of the engine. Every core is the engine's own `all`, so the last stop of the
    /// CPUs asks for that.
    #[must_use]
    pub fn change(&self, stop: u32) -> Change {
        let value = self.value(stop);
        match self.memory {
            true => settings::memory(value),
            false if value == self.hi => settings::cpus(0),
            false => settings::cpus(value),
        }
    }

    /// What handing the size back to the engine asks.
    #[must_use]
    pub fn handed_back(&self) -> Change {
        if self.memory {
            settings::memory(0)
        } else {
            settings::cpus(0)
        }
    }

    /// The change one stop up or down asks; none at that end. A size between two stops goes to the nearer one in
    /// that direction.
    #[must_use]
    pub fn beside(&self, larger: bool) -> Option<Change> {
        let at = self.at.clamp(self.lo, self.hi);
        let from = at - self.lo;
        let stop = if larger {
            from / self.step + 1
        } else {
            from.checked_sub(1)? / self.step
        };
        (stop <= self.steps()).then(|| self.change(stop))
    }

    /// The scale on one line of a terminal: its ends, a bar filled to where it stands, and how to hand it back.
    #[must_use]
    pub fn bar(&self) -> Line {
        let filled = self.stop() * (BAR - 1) / self.steps().max(1);
        let rest = (BAR - 1 - filled) as usize;
        let line = Line::new()
            .dim(format!("{} ", self.word(0)))
            .bright(format!("{}●", "━".repeat(filled as usize)))
            .dim(format!("{} {}", "─".repeat(rest), self.word(self.steps())));
        match (self.own, self.memory) {
            (true, true) => line.bright("  [auto]"),
            (true, false) => line.bright("  [all]"),
            (false, true) => line.dim("   ⏎ auto hands it back"),
            (false, false) => line,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::settings::{cpus, memory};

    fn mac() -> SettingsView {
        SettingsView {
            sized: true,
            memory_auto_mb: 12288,
            memory_host_mb: 16384,
            cpus_host: 8,
            ..SettingsView::default()
        }
    }

    #[test]
    fn memory_goes_a_gigabyte_at_a_time_up_to_the_machines_own() {
        let s = scale("Memory", &mac()).unwrap();
        assert_eq!((s.lo, s.hi, s.step, s.steps()), (2048, 16384, 1024, 14));
        assert_eq!((s.at, s.own, s.stop()), (12288, true, 10));
        assert_eq!((s.word(0), s.word(14)), ("2 GB".into(), "16 GB".into()));
        assert_eq!(s.said(4), "up to 6 GB");
        assert_eq!(s.change(4), memory(6144));
        assert_eq!(s.handed_back(), memory(0));
    }

    #[test]
    fn a_small_machine_is_offered_half_gigabytes() {
        let mut v = mac();
        v.memory_host_mb = 8192;
        v.memory_auto_mb = 6144;
        let s = scale("Memory", &v).unwrap();
        assert_eq!((s.step, s.steps()), (512, 12));
        assert_eq!(s.said(1), "up to 2.5 GB");
        // A machine with odd megabytes ends on a whole stop below them.
        v.memory_host_mb = 36700;
        assert_eq!(scale("Memory", &v).unwrap().hi, 35840);
    }

    #[test]
    fn cpus_go_a_core_at_a_time_and_the_last_stop_is_all() {
        let mut v = mac();
        let s = scale("CPUs", &v).unwrap();
        assert_eq!((s.lo, s.hi, s.steps(), s.stop(), s.own), (1, 8, 7, 7, true));
        assert_eq!(s.said(7), "all 8 cores");
        assert_eq!(s.said(2), "3 of 8 cores");
        assert_eq!(s.change(2), cpus(3));
        assert_eq!(s.change(7), cpus(0), "every core is the engine's own");
        assert_eq!(s.beside(true), None);
        assert_eq!(s.beside(false), Some(cpus(7)));
        v.cpus = Some(7);
        assert_eq!(scale("CPUs", &v).unwrap().beside(true), Some(cpus(0)));
        v.cpus = Some(1);
        assert_eq!(scale("CPUs", &v).unwrap().beside(false), None);
    }

    #[test]
    fn a_step_goes_one_stop_and_a_size_between_two_goes_to_the_nearer() {
        let mut v = mac();
        // The engine's own stands where it chose: a step leaves from there.
        let s = scale("Memory", &v).unwrap();
        assert_eq!(s.beside(true), Some(memory(13312)));
        assert_eq!(s.beside(false), Some(memory(11264)));
        v.memory_mb = Some(2048);
        assert_eq!(scale("Memory", &v).unwrap().beside(false), None);
        v.memory_mb = Some(16384);
        assert_eq!(scale("Memory", &v).unwrap().beside(true), None);
        // 6500 MiB was typed: up is 7 GB, down is 6 GB, and the knob stands at the nearer, 6 GB.
        v.memory_mb = Some(6500);
        let s = scale("Memory", &v).unwrap();
        assert_eq!(s.beside(true), Some(memory(7168)));
        assert_eq!(s.beside(false), Some(memory(6144)));
        assert_eq!(s.stop(), 4);
    }

    #[test]
    fn nothing_is_offered_where_sizes_cannot_be_set() {
        let mut v = mac();
        assert_eq!(scale("Proxy", &v), None);
        v.sized = false;
        assert_eq!(scale("Memory", &v), None);
        assert_eq!(scale("CPUs", &v), None);
        // One core, or no more memory than the VM starts with: there is nothing to move.
        v.sized = true;
        v.cpus_host = 1;
        v.memory_host_mb = 2048;
        assert_eq!(scale("Memory", &v), None);
        assert_eq!(scale("CPUs", &v), None);
    }

    #[test]
    fn the_bar_fills_to_where_it_stands() {
        let mut v = mac();
        assert_eq!(
            scale("Memory", &v).unwrap().bar().plain(),
            "2 GB ━━━━━━━━━━━━━━━━●─────── 16 GB  [auto]"
        );
        v.memory_mb = Some(2048);
        assert_eq!(
            scale("Memory", &v).unwrap().bar().plain(),
            "2 GB ●─────────────────────── 16 GB   ⏎ auto hands it back"
        );
        v.cpus = Some(4);
        assert_eq!(
            scale("CPUs", &v).unwrap().bar().plain(),
            "1 ━━━━━━━━━●────────────── 8"
        );
        v.cpus = None;
        assert_eq!(
            scale("CPUs", &v).unwrap().bar().plain(),
            "1 ━━━━━━━━━━━━━━━━━━━━━━━● 8  [all]"
        );
    }
}
