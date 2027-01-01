//! A first start whose block names no TCP port. Its check is no more enough there than elsewhere (`first_port.rs`): the server
//! that runs the scripts of a first start answers it. So what its image says takes the place of the `port`: one of the ports
//! that it serves on (`EXPOSE`) has to listen for others. Only an image that sets itself up once, on a volume that is new, is
//! judged so (`Keeps::SetsUp`), and only while it runs the image's own program: a worker, a tool, any other image, or a
//! database's image that runs a script of a person's is ready with its check, and nothing is asked about it.
//!
//! | Its image, and what is seen of it                          | Its first start                                         |
//! |------------------------------------------------------------|---------------------------------------------------------|
//! | one of its ports listens for others, and the check passes  | is finished                                             |
//! | none does                                                  | is waited for, its `ready_timeout` at most              |
//! | the same, and that time is over                            | is awake, that is said with the ways out, and what needs it starts. It is not noted as finished |
//! | exposes none, or nobody can tell what listens              | is awake with its check, and finished when that run is [`OLD_ENOUGH`] |
//!
//! While it is not noted as finished a stop of it warns, and no idle rule puts it to sleep.

use super::ContainerPlanner;
use super::first_run::{is_ready, run_of};
use super::ready::{ENGINES_OWN, now_ms};
use super::unfinished::{self, Mark, UNSEEN};
use doze_containers_proto::control::ContainerView;
use doze_volume_copy::as_made::Serves;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// How long one has run that is taken for finished with its check alone, where nothing else can show it. A guess: scripts that
/// take longer are cut by a stop after that, and nobody is warned.
const OLD_ENOUGH: Duration = Duration::from_secs(600);
/// How many ports are named.
const MOST: usize = 4;

/// What shows, beside its check, that a first start is over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Shows {
    /// The port of its block.
    Port(u16),
    /// One of these, which its image serves on.
    Image(Vec<u16>),
    /// Nothing but time.
    Nothing,
}

impl ContainerPlanner {
    /// Whether its block has it run another program than `its`, its image's own: an entrypoint that does not lead to the
    /// image's, or a command that begins with another program. Either may be written out, or wrapped
    /// (`sh -c "exec docker-entrypoint.sh postgres"`): then what follows the image's entrypoint counts.
    pub(super) fn runs_another(&self, its: &Serves) -> bool {
        let request = &self.want.request;
        let other = request
            .entrypoint
            .as_ref()
            .filter(|e| **e != its.entrypoint);
        let given = other.into_iter().chain(&request.command).flatten();
        let words: Vec<&str> = given.flat_map(|w| w.split_whitespace()).map(bare).collect();
        let entry = its.entrypoint.last().map(|e| file_name(e));
        let begins = match words.iter().rposition(|w| Some(file_name(w)) == entry) {
            Some(at) => words.get(at + 1),
            None if other.is_some() => return true,
            None => words.first(),
        };
        // A dash begins words for the image's program, a `$` what a shell puts there, which is not known.
        begins.is_some_and(|w| !w.starts_with(['-', '$']) && *w != its.program)
    }

    /// Its block names no port and has it run another program than its image does: that sets nothing up.
    pub(super) fn is_a_job(&self) -> bool {
        self.port().is_none() && !is_at_work(&self.first.marks(&self.all_its()))
    }

    /// What its first start waits for once its check has passed; `None`: for nothing.
    pub(super) fn shows(&self) -> Option<Shows> {
        if !self.began.shut.load(Ordering::Relaxed) {
            return None;
        }
        if self.port().is_some() {
            return self.waits_for_port().map(Shows::Port);
        }
        let marks = self.first.marks(&self.all_its());
        if !is_at_work(&marks) {
            return None;
        }
        Some(match exposed(&marks) {
            none if none.is_empty() => Shows::Nothing,
            ports => Shows::Image(ports),
        })
    }

    /// The port of its block; those of its image when that names none.
    pub(super) fn its_ports(&self) -> Vec<u16> {
        match self.port() {
            Some(port) => vec![port],
            None => exposed(&self.first.marks(&self.all_its())),
        }
    }

    /// That no port listens of those one waits for, in words that go on with `yet`; `None`: none is waited for.
    pub(super) fn nothing_listens(&self) -> Option<String> {
        self.waits_for_port()?;
        Some(match self.port() {
            Some(port) => format!("nothing listens on its port {port}"),
            None => format!("nothing listens on {}", of_image(&self.its_ports())),
        })
    }

    /// What to write when nothing is being set up there.
    pub(super) fn way_out(&self) -> String {
        let block = &self.want.block;
        match self.port() {
            Some(_) if unfinished::sets_up(&self.first.marks(&self.all_its())) => format!(
                "If `doze logs {block}` shows that its set-up is over, `doze up --as-is {block}` says so"
            ),
            Some(_) => "One that serves nobody outside needs no `port`".to_owned(),
            None => format!(
                "If it serves on another, write `port = …` in its block; if `doze logs {block}` shows that its set-up is over, `doze up --as-is {block}` says so"
            ),
        }
    }

    /// Whether one that waits for a port of its image has had its time for that: what needs it waits no longer.
    pub(super) fn had_its_time(&self) -> bool {
        let passed = *crate::lock(&self.began.passed_at);
        let within = self.want.ready_timeout.unwrap_or(ENGINES_OWN);
        self.port().is_none() && passed.is_none_or(|at: Instant| at.elapsed() >= within)
    }

    /// Whether what is seen in `v`, where its check passes, is enough to call the first start of `marks` finished.
    pub(super) fn is_over_in(&self, v: &ContainerView, marks: &[Mark]) -> bool {
        match self.is_open_in(v) {
            Some(open) => open,
            None if self.port().is_none() && !is_at_work(marks) => true,
            None => {
                let run = run_of(v);
                let its = |m: &Mark| unfinished::sets_up(std::slice::from_ref(m)) && m.run == run;
                let ran = v.started_ms.map(|at| now_ms().saturating_sub(at));
                let old = ran.is_some_and(|ms| Duration::from_millis(ms) >= OLD_ENOUGH);
                old && is_ready(v) && marks.iter().any(its)
            }
        }
    }

    /// Its check passes, and nothing else can show whether its first start is over: it is awake, and not finished before time
    /// says so.
    pub(super) fn is_awake_unseen(&self) {
        let marks = self.first.marks(&self.all_its());
        if !unfinished::sets_up(&marks) || self.port().is_none() && !is_at_work(&marks) {
            return self.is_ready_now();
        }
        self.may_be_missed(UNSEEN);
        self.began.shut.store(false, Ordering::Relaxed);
        self.began.unseen.store(true, Ordering::Relaxed);
        self.looks_at_ports();
    }

    pub(super) fn is_unseen(&self) -> bool {
        self.began.unseen.load(Ordering::Relaxed)
            && unfinished::sets_up(&self.first.marks(&self.all_its()))
    }

    /// Its check passed, after its time was over.
    pub(super) fn passes_late(&self) {
        match self.shows() {
            Some(Shows::Image(_)) => {
                self.began.passes();
                self.is_awake_by_its_check();
            }
            Some(Shows::Nothing) => self.is_awake_unseen(),
            Some(Shows::Port(_)) | None => self.is_ready_now(),
        }
    }
}

impl super::first_run::Began {
    /// Its check has passed in this start.
    pub(super) fn passes(&self) {
        *crate::lock(&self.passed_at) = Some(Instant::now());
        self.passed.store(true, Ordering::Relaxed);
    }
}

/// A word of a shell's text without what stands around it there.
fn bare(word: &str) -> &str {
    word.trim_matches(['"', '\'', ';'])
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The program of its image sets one of them up.
fn is_at_work(marks: &[Mark]) -> bool {
    let its = |m: &Mark| !m.another && unfinished::sets_up(std::slice::from_ref(m));
    marks.iter().any(its)
}

/// Those that the image of a first start under way serves on.
pub(super) fn exposed(marks: &[Mark]) -> Vec<u16> {
    let its = |m: &&Mark| is_at_work(std::slice::from_ref(*m));
    let it = marks.iter().filter(its).find(|m| !m.exposes.is_empty());
    it.map(|m| m.exposes.clone()).unwrap_or_default()
}

/// `port 3306 or 33060 of its image`.
pub(super) fn of_image(ports: &[u16]) -> String {
    let named: Vec<String> = ports.iter().take(MOST).map(u16::to_string).collect();
    let more = if ports.len() > MOST { " or others" } else { "" };
    format!("port {}{more} of its image", named.join(" or "))
}

#[cfg(test)]
#[path = "no_port_tests.rs"]
mod tests;
