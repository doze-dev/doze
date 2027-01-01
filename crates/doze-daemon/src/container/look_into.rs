//! Whether the first start of a container was finished, asked before each start and before a backup: what is noted of its
//! volumes (`unfinished.rs`), and, for one that began and ended, what is in them. That look mounts them in a container of
//! doze's own for a moment, so it is made only when a first start ended without being ready, and once for each.

use super::first_run::{is_ready, run_of};
use super::first_start::VOLUME_LABEL;
use super::last;
use super::unfinished::{
    Came, Copies, Cut, Judged, Keeps, Mark, OPEN, OUTSIDE, SCRIPTS, Unfinished, copied, judged,
    sets_up,
};
use super::{ContainerPlanner, engine, kept};
use doze_containers_proto::control::{ContainerPhase, ContainerView, ReadyState};
use doze_runspec::Mount;
use doze_volume_copy::Engine;
use doze_volume_copy::as_made::{self, At, Serves};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// How long the look may take. What is not known by then may have been written.
const LOOKS_WITHIN: Duration = Duration::from_secs(60);

/// Whether something was written into each of these volumes of the container, in their order.
type Written = fn(&Engine, &str, &[At]) -> Result<Vec<bool>, String>;

/// What the engine is asked; a test answers in its place.
#[derive(Debug, Clone, Copy)]
pub(super) struct Eyes {
    /// Where the image, of these names the first the engine has, declares its own data.
    pub(super) declares: fn(&Engine, &[String]) -> Result<Vec<String>, String>,
    /// What the image of these names runs, and on which ports it serves.
    pub(super) serves: fn(&Engine, &[String]) -> Serves,
    /// Whether the image of this container, which never started, has something at this path.
    pub(super) has: fn(&Engine, &str, &str) -> bool,
    pub(super) written: Written,
}

impl Default for Eyes {
    fn default() -> Eyes {
        Eyes {
            declares,
            serves,
            has,
            written,
        }
    }
}

fn declares(engine: &Engine, names: &[String]) -> Result<Vec<String>, String> {
    let until = Instant::now() + LOOKS_WITHIN;
    let mut why = String::new();
    for name in names {
        match as_made::declares(engine, name, &|| Instant::now() > until) {
            Ok(all) => return Ok(all),
            Err(e) => why = e.to_string(),
        }
    }
    Err(why)
}

fn serves(engine: &Engine, names: &[String]) -> Serves {
    let until = Instant::now() + LOOKS_WITHIN;
    let of = |name: &String| as_made::serves(engine, name, &|| Instant::now() > until).ok();
    names.iter().find_map(of).unwrap_or_default()
}

fn has(engine: &Engine, container: &str, path: &str) -> bool {
    let until = Instant::now() + LOOKS_WITHIN;
    as_made::has(engine, container, path, &|| Instant::now() > until)
}

fn written(engine: &Engine, container: &str, volumes: &[At]) -> Result<Vec<bool>, String> {
    let until = Instant::now() + LOOKS_WITHIN;
    let stop = || Instant::now() > until;
    as_made::written(engine, container, volumes, &stop).map_err(|e| e.to_string())
}

/// The container's program runs, or is about to.
fn runs(v: Option<&ContainerView>) -> bool {
    use ContainerPhase::{Asleep, Created, Exited};
    v.is_some_and(|v| !matches!(v.phase, Asleep | Created | Exited))
}

/// It never started.
fn is_fresh(v: &ContainerView) -> bool {
    v.phase == ContainerPhase::Created && v.started_ms.is_none()
}

/// `path` is at, under or above one of `all`.
fn lies_at(path: &str, all: &[String]) -> bool {
    let path = Path::new(path);
    let near = |own: &String| path.starts_with(own) || Path::new(own).starts_with(path);
    all.iter().any(near)
}

/// How the run of `v` ended that was never ready, and whether it did so by itself: then its log says why.
fn how(v: Option<&ContainerView>) -> (String, bool) {
    const KILLED: i32 = 128 + 9;
    let stopped = ("it was stopped before it was ready".to_owned(), false);
    let ended = |v: &&ContainerView| v.phase == ContainerPhase::Exited && v.stopped_by.is_none();
    let Some(v) = v.filter(ended) else {
        return stopped;
    };
    match v.exit_code {
        _ if v.oom == Some(true) => {
            let why = "it was killed, for it needed more memory than there is";
            (why.into(), false)
        }
        Some(KILLED) => ("it was killed before it was ready".into(), false),
        Some(code) => (format!("it ended by itself with exit code {code}"), true),
        None => stopped,
    }
}

/// What is said of `m` when doze may have missed that its first start was finished; `there`: its container, as it is now.
fn missed(m: &Mark, there: Option<&ContainerView>) -> Option<Cut> {
    let run = there.map(run_of).unwrap_or_default();
    let how = match m.missed.as_str() {
        // Which run it was is not known: that is no word on who started it.
        "" if m.run == run || m.run.is_empty() => return None,
        "" => OUTSIDE,
        why => why,
    };
    Some(Cut {
        how: how.to_owned(),
        failed: false,
        whole: true,
    })
}

/// Where `volume` is mounted.
fn place(mounts: &[Mount], volume: &str) -> Option<String> {
    let is = |m: &&Mount| kept::named(std::slice::from_ref(*m)).any(|n| n == volume);
    mounts.iter().find(is).map(|m| m.target().to_owned())
}

impl ContainerPlanner {
    /// A program is about to be started on its volumes: noted before it is.
    pub(super) fn first_begins(&self) -> Result<(), String> {
        self.first.mend();
        let its = self.all_its();
        let there = self.now().ok().flatten();
        let up = runs(there.as_ref());
        let resumes = self.began.resumes.load(Ordering::Relaxed);
        if resumes {
            self.first.goes_on(&its)?;
        } else if !up && let Some(it) = self.unfinished() {
            // It ended since that was asked.
            return Err(it.refusal());
        }
        let fresh = there.as_ref().is_none_or(is_fresh);
        let marks = self.first.marks(&its);
        let first = |m: &&Mark| !m.settled && matches!(m.came, Came::New | Came::Begun);
        let first: Vec<&Mark> = marks.iter().filter(first).collect();
        if !first.is_empty() {
            let keeps = self.keeps(&first, there.as_ref());
            let sets_up = keeps.values().any(|k| *k == Keeps::SetsUp);
            let serves = match sets_up {
                true => (self.eyes.serves)(&self.engine(), &self.images(there.as_ref())),
                false => Serves::default(),
            };
            let other = sets_up && self.runs_another(&serves.program);
            self.first.begins(&its, &keeps, (&serves.ports, other))?;
        }
        let new = resumes || first.iter().any(|m| m.came == Came::New);
        let shown = there.as_ref().map(run_of).unwrap_or_default();
        let marks = self.first.marks(&its);
        self.began.begins(&marks, (new, fresh), (shown, up));
        self.began.resumes.store(false, Ordering::Relaxed);
        Ok(())
    }

    /// What its image does with each of these volumes. Asked before its container starts for the first time, and noted; empty
    /// for one that has started, or an engine that does not say.
    fn keeps(&self, volumes: &[&Mark], there: Option<&ContainerView>) -> BTreeMap<String, Keeps> {
        let Some(it) = there.filter(|v| is_fresh(v)) else {
            return BTreeMap::new();
        };
        let engine = self.engine();
        let Ok(own) = (self.eyes.declares)(&engine, &self.images(Some(it))) else {
            return BTreeMap::new();
        };
        let mounts = self.mounts(Some(it));
        let its = |m: &&Mark| place(&mounts, &m.volume).is_some_and(|at| lies_at(&at, &own));
        let sets_up = volumes.iter().any(&its) && (self.eyes.has)(&engine, &it.id, SCRIPTS);
        let of = |m: &&Mark| match (its(m), sets_up) {
            (false, _) => Keeps::Elsewhere,
            (true, false) => Keeps::Own,
            (true, true) => Keeps::SetsUp,
        };
        volumes.iter().map(|m| (m.volume.clone(), of(m))).collect()
    }

    /// Why nothing starts on what a first start left (blocking, for a moment); `None`: it may start. An engine that does not
    /// say is no reason to refuse: the start itself says what is wrong.
    pub(crate) fn unfinished(&self) -> Option<Unfinished> {
        match self.judge() {
            Ok((Judged::Refused(volumes, cut), _)) => {
                Some(Unfinished::of(&self.want, volumes, cut))
            }
            Ok(_) => None,
            Err(why) => {
                crate::say::say(format_args!(
                    "container {}: whether its first start was finished is not known: {why}",
                    self.want.block
                ));
                None
            }
        }
    }

    /// What a backup does with its data; and what is said of a first start that was not finished.
    pub(super) fn copies(&self) -> Result<(Copies, Option<Unfinished>), String> {
        let (now, there) = self.judge()?;
        let runs = runs(there.as_ref());
        if now == Judged::Goes && !runs {
            return Ok((Copies::AsAny, None));
        }
        let marks = self.noted_there(&self.all_its())?;
        if let Some(said) = there
            .filter(|_| runs)
            .and_then(|v| self.runs_on(&marks, &v))
        {
            return Ok((Copies::Named, Some(said)));
        }
        let does = copied(&marks, runs);
        let said = match now {
            Judged::Refused(volumes, cut) => Some(Unfinished::of(&self.want, volumes, cut)),
            _ => None,
        };
        Ok((does, said))
    }

    /// One that runs and may be whole though doze did not see it finish: its time to start is over, and its port is open, or
    /// another one (`port_meant.rs`). A copy cuts nothing off there. Where nobody can tell of its port, it could be at work still.
    fn runs_on(&self, marks: &[Mark], v: &ContainerView) -> Option<Unfinished> {
        let first = |m: &&Mark| sets_up(std::slice::from_ref(*m));
        let its: Vec<&Mark> = marks.iter().filter(first).collect();
        let missed = its.iter().map(|m| m.missed.as_str());
        let how = missed.fold(OUTSIDE, |how, m| if m.is_empty() { how } else { m });
        let starts = v.ready.as_ref().map(|r| r.state) == Some(ReadyState::Starting);
        // With another `port` than its block names it is as whole.
        let other = its.iter().any(|m| !m.opened.is_empty());
        if starts || !other && self.is_open_in(v) != Some(true) {
            return None;
        }
        let cut = Cut {
            how: how.to_owned(),
            failed: false,
            whole: true,
        };
        let volumes = its.iter().map(|m| m.volume.clone()).collect();
        (!its.is_empty()).then(|| Unfinished::of(&self.want, volumes, cut))
    }

    /// It is about to be stopped for a copy: one that may be whole goes on after that as before it, and nobody is asked.
    pub(crate) fn is_copied(&self) {
        let whole = matches!(self.copies(), Ok((Copies::Named, Some(_))));
        let begun = sets_up(&self.first.marks(&self.all_its()));
        self.began.copied.store(whole && begun, Ordering::Relaxed);
    }

    /// The copy is done, and it is about to be started again; `false`: that is over.
    pub(crate) fn resumes(&self, now: bool) {
        let was = self.began.copied.swap(false, Ordering::Relaxed);
        self.began.resumes.store(now && was, Ordering::Relaxed);
    }

    fn engine(&self) -> Engine {
        Engine {
            who: engine::CLIENT,
            ..Engine::of(&self.home)
        }
    }

    /// The names of its image, the surest first.
    fn images(&self, there: Option<&ContainerView>) -> Vec<String> {
        let its = there.map(|v| [v.image_digest.to_string(), v.image.clone()]);
        let mut all: Vec<String> = its.into_iter().flatten().collect();
        all.push(self.want.image.clone());
        all
    }

    /// Its first start runs, and is not finished.
    pub(crate) fn sets_up(&self) -> bool {
        matches!(self.copies(), Ok((Copies::Waits, _)))
    }

    /// A person says that what a first start left is good; `false`: that was not in question. `starts`: the daemon waits for
    /// it to be ready. One that is awake is finished with that word, and may sleep.
    ///
    /// # Errors
    /// Its first start is under way, it is not known whether it runs, or it cannot be written down.
    pub(crate) fn use_as_it_is(&self, starts: bool) -> Result<bool, String> {
        let _held = crate::lock(&self.work);
        let its = self.all_its();
        let marks = self.first.marks(&its);
        if judged(&marks, false) == Judged::Goes {
            return Ok(false);
        }
        let there = self.now()?;
        let up = runs(there.as_ref());
        if up && starts {
            let block = &self.want.block;
            return Err(format!(
                "the first start of {block} is under way: what it makes cannot be taken as it is before `doze status` says that {block} is awake, or late\nfix: wait for that; `doze logs {block}` shows what it does"
            ));
        }
        self.first.came(&its, |came| match came {
            Came::Half(_) | Came::Begun => Came::AsItIs,
            came => came,
        })?;
        if up {
            self.began.is_good();
            if there.as_ref().is_some_and(is_ready) {
                self.is_ready_now();
            }
            self.use_ended();
        }
        Ok(true)
    }

    fn now(&self) -> Result<Option<ContainerView>, String> {
        engine::found(&self.socket, &self.want)
    }

    /// As its volumes are noted, once those that a start began on and nothing runs on are looked into; and its
    /// container, as far as it was asked for.
    fn judge(&self) -> Result<(Judged, Option<ContainerView>), String> {
        let its = self.all_its();
        let marks = self.first.marks(&its);
        // Nothing is asked of the engine for one that was ready once.
        let resumes = || self.began.resumes.load(Ordering::Relaxed);
        if judged(&marks, false) == Judged::Goes || resumes() || self.is_put_right(&marks)? {
            return Ok((Judged::Goes, None));
        }
        let _looks = crate::lock(&self.looks);
        let there = self.now()?.map(|v| self.with_ports(v));
        let up = runs(there.as_ref());
        if let Some(v) = &there {
            self.opened_since(v)?;
        }
        let begun = match judged(&self.noted_there(&its)?, up) {
            Judged::Looks(begun) => begun,
            now => return Ok((now, there)),
        };
        self.look_into(&begun, there.as_ref())?;
        Ok((judged(&self.noted_there(&its)?, up), there))
    }

    /// As those of its volumes are noted that the engine has. One that is gone, or is another one of its name, is not the one
    /// that the note speaks of.
    fn noted_there(&self, its: &[String]) -> Result<Vec<Mark>, String> {
        let all = engine::all_volumes(&mut engine::connect(&self.socket)?)?;
        let mut marks = self.first.marks(its);
        marks.retain(|m| {
            all.iter().any(|v| {
                let id = v.labels.get(VOLUME_LABEL).unwrap_or(&v.name);
                v.name == m.volume && *id == m.id
            })
        });
        Ok(marks)
    }

    /// Looks into the volumes `begun`, and notes what they are.
    fn look_into(&self, begun: &[String], there: Option<&ContainerView>) -> Result<(), String> {
        let mounts = self.mounts(there);
        let at = |volume: &String| {
            Some(At {
                volume: volume.clone(),
                path: place(&mounts, volume)?,
            })
        };
        let all: Vec<At> = begun.iter().filter_map(at).collect();
        let engine = self.engine();
        let written = self.written(&engine, &all);
        let (how, by_itself) = how(there);
        // The engine keeps which ports listened while it sleeps.
        let open = there.is_some_and(|v| self.is_open_in(v) == Some(true));
        let cut = Cut {
            how: if open { OPEN.to_owned() } else { how },
            failed: by_itself && !open,
            whole: open,
        };
        let marks = self.first.marks(begun);
        for (a, written) in all.iter().zip(&written) {
            let its = std::slice::from_ref(&a.volume);
            let mark = marks.iter().find(|m| m.volume == a.volume);
            let cut = mark.and_then(|m| missed(m, there)).unwrap_or(cut.clone());
            self.first.looked(its, *written, &cut)?;
        }
        let half = self.first.marks(begun).iter().any(|m| m.came.is_half());
        if written.contains(&true) && !half {
            let it = Unfinished::of(&self.want, begun.to_vec(), cut);
            crate::say::say(format_args!("{}", it.goes_on()));
        }
        Ok(())
    }

    /// Whether something was written into each of `own`; what cannot be seen may have been.
    fn written(&self, engine: &Engine, own: &[At]) -> Vec<bool> {
        if own.is_empty() {
            return Vec::new();
        }
        let its = &self.want.container;
        (self.eyes.written)(engine, its, own).unwrap_or_else(|why| {
            crate::say::say(format_args!(
                "container {}: doze could not look into its volumes, and takes them for written to: {why}",
                self.want.block
            ));
            vec![true; own.len()]
        })
    }

    /// Where each of its volumes is mounted: as the container has it, or had it.
    fn mounts(&self, there: Option<&ContainerView>) -> Vec<Mount> {
        let mut all = there.map(|v| v.request.mounts.clone()).unwrap_or_default();
        all.extend(self.want.request.mounts.iter().cloned());
        let last = last::read(self.first.folder()).ok().flatten();
        all.extend(last.map(|l| l.mounts).unwrap_or_default());
        all
    }
}

#[cfg(test)]
#[path = "look_into_tests.rs"]
mod tests;
