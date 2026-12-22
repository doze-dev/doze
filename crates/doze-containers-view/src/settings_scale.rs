//! A size's scale: the stops a slider, or `[` and `]`, moves the memory ceiling and the CPU count through. Memory
//! goes a gigabyte at a time (half of one on a small machine) from what the VM starts with, CPUs a core at a time
//! from one; both end at four fifths of the machine's own, so the containers are never offered all of it. The
//! engine checks every value asked of it and takes more when it is typed; this only says which a surface offers.

use crate::Line;
use crate::settings::{self, Change};
use doze_containers_proto::control::SettingsView;

/// The least memory offered: what the engine's VM starts with, below which the engine refuses.
const LEAST_MB: u32 = 2048;
/// A machine with this much memory or less is offered half gigabytes.
const SMALL_MB: u32 = 8192;
/// The most of the machine's memory and cores a scale offers, in fifths: the rest stays the machine's.
const MOST_FIFTHS: u32 = 4;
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
    /// What is kept, or what the engine chose when it decides; past `hi` when more was typed, or the engine chose
    /// more.
    pub at: u32,
    /// The engine decides (`auto`, `all`).
    pub own: bool,
    /// The machine's own: its memory, its cores.
    pub whole: u32,
    /// A surface offers to hand it back to the engine (`Auto`): always for memory; for the CPUs only when the
    /// engine says what it would choose, since an older engine's choice is every core, more than the scale offers.
    pub hands_back: bool,
}

/// The scale of the size row `label`; none for a row that is typed, on a host where sizes cannot be set, and on
/// a machine too small to have two stops.
#[must_use]
pub fn scale(label: &str, v: &SettingsView) -> Option<Scale> {
    let scale = match crate::settings::Setting::of(label)? {
        crate::settings::Setting::Memory if v.sized => {
            let step = if v.memory_host_mb <= SMALL_MB {
                512
            } else {
                1024
            };
            Scale {
                memory: true,
                lo: LEAST_MB,
                hi: v.memory_host_mb / 5 * MOST_FIFTHS / step * step,
                step,
                at: v.memory_mb.unwrap_or(v.memory_auto_mb),
                own: v.memory_mb.is_none(),
                whole: v.memory_host_mb,
                hands_back: true,
            }
        }
        crate::settings::Setting::Cpus if v.sized => Scale {
            memory: false,
            lo: 1,
            hi: v.cpus_host * MOST_FIFTHS / 5,
            step: 1,
            at: v.cpus.or(v.cpus_auto).unwrap_or(v.cpus_host),
            own: v.cpus.is_none(),
            whole: v.cpus_host,
            hands_back: v.cpus_auto.is_some(),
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
            settings::cpus_said(Some(value), self.whole)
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

    /// What moving to `stop` asks of the engine.
    #[must_use]
    pub fn change(&self, stop: u32) -> Change {
        let value = self.value(stop);
        if self.memory {
            settings::memory(value)
        } else {
            settings::cpus(value)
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
    /// that direction, and one past the last stop comes down to it.
    #[must_use]
    pub fn beside(&self, larger: bool) -> Option<Change> {
        if self.at > self.hi {
            return (!larger).then(|| self.change(self.steps()));
        }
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
        match (self.own, self.hands_back) {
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
    fn memory_goes_a_gigabyte_at_a_time_up_to_four_fifths_of_the_machine() {
        let s = scale("Memory", &mac()).unwrap();
        assert_eq!((s.lo, s.hi, s.step, s.steps()), (2048, 12288, 1024, 10));
        assert_eq!((s.at, s.own, s.stop()), (12288, true, 10));
        assert_eq!((s.word(0), s.word(10)), ("2 GB".into(), "12 GB".into()));
        assert_eq!(s.said(4), "up to 6 GB");
        assert_eq!(s.change(4), memory(6144));
        assert_eq!(s.handed_back(), memory(0));
        // 36 GB: the last stop is 28 GB, the whole gigabytes in four fifths of it.
        let mut v = mac();
        v.memory_host_mb = 36864;
        assert_eq!(scale("Memory", &v).unwrap().hi, 28672);
    }

    #[test]
    fn a_small_machine_is_offered_half_gigabytes() {
        let mut v = mac();
        v.memory_host_mb = 8192;
        v.memory_auto_mb = 6144;
        let s = scale("Memory", &v).unwrap();
        assert_eq!((s.step, s.hi, s.steps()), (512, 6144, 8));
        assert_eq!(s.said(1), "up to 2.5 GB");
    }

    #[test]
    fn cpus_go_a_core_at_a_time_up_to_four_fifths_of_the_machine() {
        let mut v = mac();
        // An older engine's own is every core, past the last stop: the knob stands at the end, with no Auto.
        let s = scale("CPUs", &v).unwrap();
        assert!(!s.hands_back);
        assert_eq!((s.lo, s.hi, s.steps(), s.stop(), s.own), (1, 6, 5, 5, true));
        assert_eq!(s.said(5), "6 of 8 cores");
        assert_eq!(s.change(5), cpus(6));
        assert_eq!(s.handed_back(), cpus(0));
        assert_eq!(s.beside(true), None, "nothing past the last stop");
        assert_eq!(
            s.beside(false),
            Some(cpus(6)),
            "down from all is the last stop"
        );
        v.cpus = Some(5);
        assert_eq!(scale("CPUs", &v).unwrap().beside(true), Some(cpus(6)));
        v.cpus = Some(6);
        assert_eq!(scale("CPUs", &v).unwrap().beside(true), None);
        v.cpus = Some(1);
        assert_eq!(scale("CPUs", &v).unwrap().beside(false), None);
        v.cpus_host = 18;
        assert_eq!(scale("CPUs", &v).unwrap().hi, 14);
    }

    #[test]
    fn an_engine_that_says_its_own_cpus_stands_there_and_takes_them_back() {
        let mut v = mac();
        v.cpus_auto = Some(6);
        let s = scale("CPUs", &v).unwrap();
        assert_eq!((s.at, s.stop(), s.own, s.hands_back), (6, 5, true, true));
        assert_eq!(s.bar().plain(), "1 ━━━━━━━━━━━━━━━━━━━━━━━● 6  [auto]");
        assert_eq!(
            crate::settings::cpus_word(&v),
            "6 of 8 cores (sized for this machine)"
        );
        v.cpus = Some(3);
        let s = scale("CPUs", &v).unwrap();
        assert!(s.bar().plain().ends_with("⏎ auto hands it back"));
        assert_eq!(crate::settings::cpus_word(&v), "3 of 8 cores");
        // Every core, typed: said as all of them, with the knob at the end of the scale.
        v.cpus = Some(8);
        assert_eq!(crate::settings::cpus_word(&v), "all 8 cores");
        assert_eq!(scale("CPUs", &v).unwrap().stop(), 5);
    }

    #[test]
    fn a_step_goes_one_stop_and_a_size_between_two_goes_to_the_nearer() {
        let mut v = mac();
        v.memory_mb = Some(8192);
        let s = scale("Memory", &v).unwrap();
        assert_eq!(s.beside(true), Some(memory(9216)));
        assert_eq!(s.beside(false), Some(memory(7168)));
        v.memory_mb = Some(2048);
        assert_eq!(scale("Memory", &v).unwrap().beside(false), None);
        v.memory_mb = Some(12288);
        assert_eq!(scale("Memory", &v).unwrap().beside(true), None);
        // 6500 MiB was typed: up is 7 GB, down is 6 GB, and the knob stands at the nearer, 6 GB.
        v.memory_mb = Some(6500);
        let s = scale("Memory", &v).unwrap();
        assert_eq!(s.beside(true), Some(memory(7168)));
        assert_eq!(s.beside(false), Some(memory(6144)));
        assert_eq!(s.stop(), 4);
        // 15 GB was typed, more than the scale offers: the knob stands at its end, and down is that end.
        v.memory_mb = Some(15360);
        let s = scale("Memory", &v).unwrap();
        assert_eq!((s.stop(), s.beside(true)), (10, None));
        assert_eq!(s.beside(false), Some(memory(12288)));
    }

    #[test]
    fn nothing_is_offered_where_sizes_cannot_be_set() {
        let mut v = mac();
        assert_eq!(scale("Proxy", &v), None);
        v.sized = false;
        assert_eq!(scale("Memory", &v), None);
        assert_eq!(scale("CPUs", &v), None);
        // Two cores, or four fifths of the memory no more than the VM starts with: there is nothing to move.
        v.sized = true;
        v.cpus_host = 2;
        v.memory_host_mb = 2560;
        assert_eq!(scale("Memory", &v), None);
        assert_eq!(scale("CPUs", &v), None);
    }

    #[test]
    fn the_bar_fills_to_where_it_stands() {
        let mut v = mac();
        assert_eq!(
            scale("Memory", &v).unwrap().bar().plain(),
            "2 GB ━━━━━━━━━━━━━━━━━━━━━━━● 12 GB  [auto]"
        );
        v.memory_mb = Some(2048);
        assert_eq!(
            scale("Memory", &v).unwrap().bar().plain(),
            "2 GB ●─────────────────────── 12 GB   ⏎ auto hands it back"
        );
        v.cpus = Some(3);
        assert_eq!(
            scale("CPUs", &v).unwrap().bar().plain(),
            "1 ━━━━━━━━━●────────────── 6"
        );
        v.cpus = None;
        assert_eq!(
            scale("CPUs", &v).unwrap().bar().plain(),
            "1 ━━━━━━━━━━━━━━━━━━━━━━━● 6  [all]"
        );
    }
}
