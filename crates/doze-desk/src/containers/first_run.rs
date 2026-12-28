//! The first-run checklist (owner, 2026-12-07, after Kiri): on the app's first run, a card on Home lists what the
//! app checks to get containers ready, each step with what it found. Only steps the app really performs are listed;
//! one that failed waits with "Try again" (the app is open and usable under it); what is planned and not built yet
//! says so, and never pretends to run.
//!
//! The steps: the app finds its own command line (the `doze` it carries), finds the containers engine and hears it
//! answer (it never starts or wakes it to do so), and reads where `docker` points. Installing the engine and making
//! Doze the default Docker are not built yet.

use std::path::Path;

use doze_containers_view::docker::Docker;

use super::state::{EngineState, Reach};
use super::status;

/// Where a step is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// It found what it looked for.
    Done,
    /// It is looking.
    Working,
    /// It did not find it: it waits for "Try again" (or for a person to act).
    Failed,
    /// Planned, not built: nothing runs.
    NotBuilt,
}

/// What a step offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    /// Look again.
    TryAgain,
    /// The Engine page, whose Docker card points docker here.
    ShowHow,
}

impl Offer {
    /// Its label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Offer::TryAgain => "Try again",
            Offer::ShowHow => "Show how",
        }
    }
}

/// One step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// What it is: `Find the containers engine`.
    pub title: &'static str,
    pub state: State,
    /// What it found, or why not: `asleep · answers at its socket`.
    pub detail: String,
    /// What it offers, when it waits.
    pub offer: Option<Offer>,
}

/// What the steps were run against.
#[derive(Debug, Clone, Copy)]
pub struct Seen<'a> {
    /// The `doze` the app carries, when it could name itself.
    pub cli: Option<&'a Path>,
    /// The engine as the hub has it.
    pub engine: &'a EngineState,
    /// Where docker points, once read.
    pub docker: Option<&'a Docker>,
}

fn step(title: &'static str, state: State, detail: impl Into<String>) -> Step {
    let offer = (state == State::Failed).then_some(Offer::TryAgain);
    Step {
        title,
        state,
        detail: detail.into(),
        offer,
    }
}

fn cli(cli: Option<&Path>) -> Step {
    let title = "Find Doze's command line";
    // The app itself is not the command line a terminal types: only a `doze` (Doze.app's link beside the app,
    // or a stand-in named so) counts as found.
    let named = |p: &&Path| p.file_stem().is_some_and(|s| s == "doze");
    match cli {
        Some(p) if named(&p) => step(title, State::Done, p.display().to_string()),
        Some(_) => step(
            title,
            State::Failed,
            "no doze beside the app: Doze.app carries one, this build does not",
        ),
        None => step(
            title,
            State::Failed,
            "the app could not name its own doze: Settings and doctor need it",
        ),
    }
}

/// No engine is installed: for the first seconds on a new Mac, where the app is installing it, and for good where that failed
/// or somebody uninstalled it (`install_engine_at_start` in the app).
pub(crate) const NO_ENGINE: &str = "Doze's engine is not here yet. The app installs it when it opens, unless it was uninstalled; doze containers install does it now";

fn engine(e: &EngineState) -> Step {
    let title = "Find the containers engine";
    match (e.reach, e.engine.as_ref()) {
        (Reach::Connected, Some(v)) => step(
            title,
            State::Done,
            format!("version {} · it answers, and was not woken", v.version),
        ),
        (Reach::Unknown, _) | (Reach::Connected, None) => step(title, State::Working, "looking…"),
        (Reach::NoEngine, _) => step(title, State::Failed, NO_ENGINE),
        (Reach::Stopped, _) => step(
            title,
            State::Failed,
            "it is set up and not running; it starts when a container is run",
        ),
        (Reach::Lost, _) => step(title, State::Failed, "it answered, then stopped answering"),
    }
}

fn docker(e: &EngineState, d: Option<&Docker>) -> Step {
    let title = "See where docker points";
    if e.engine.is_none() {
        return step(title, State::Working, "after the engine answers");
    }
    let Some(d) = d else {
        return step(title, State::Working, "reading…");
    };
    let said = status::docker(d);
    if said.calm {
        return step(title, State::Done, said.text);
    }
    Step {
        title,
        state: State::Failed,
        detail: said.text,
        offer: Some(Offer::ShowHow),
    }
}

/// The steps, as of what was seen.
#[must_use]
pub fn steps(s: Seen<'_>) -> Vec<Step> {
    vec![
        cli(s.cli),
        engine(s.engine),
        docker(s.engine, s.docker),
        step(
            "Install and update the engine",
            State::NotBuilt,
            "not built yet",
        ),
        step(
            "Make Doze the default Docker",
            State::NotBuilt,
            "not built yet",
        ),
    ]
}

/// Every step that can be done is done: the card can be put away for good.
#[must_use]
pub fn finished(steps: &[Step]) -> bool {
    steps
        .iter()
        .all(|s| matches!(s.state, State::Done | State::NotBuilt))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::containers::fixtures::{day, docker_facts};

    fn states(v: &[Step]) -> Vec<State> {
        v.iter().map(|s| s.state).collect()
    }

    #[test]
    fn a_first_look_is_working_and_what_is_not_built_says_so() {
        let e = EngineState::default();
        let v = steps(Seen {
            cli: Some(Path::new("/Applications/Doze.app/Contents/MacOS/doze")),
            engine: &e,
            docker: None,
        });
        use State::{Done, NotBuilt, Working};
        assert_eq!(states(&v), [Done, Working, Working, NotBuilt, NotBuilt]);
        assert_eq!(v[3].detail, "not built yet");
        let app = steps(Seen {
            cli: Some(Path::new("/x/target/debug/doze-app")),
            engine: &e,
            docker: None,
        });
        assert_eq!(
            app[0].state,
            State::Failed,
            "the app's own binary is not the CLI"
        );
        assert!(app[0].detail.starts_with("no doze beside the app"));
        assert!(v.iter().all(|s| s.offer.is_none()));
        assert!(!finished(&v));
    }

    #[test]
    fn a_failed_step_waits_with_try_again_and_docker_not_pointed_is_no_failure() {
        let mut e = EngineState {
            reach: Reach::NoEngine,
            ..EngineState::default()
        };
        let v = steps(Seen {
            cli: None,
            engine: &e,
            docker: None,
        });
        assert_eq!(v[0].state, State::Failed);
        assert_eq!(v[0].offer, Some(Offer::TryAgain));
        assert_eq!(v[1].offer.unwrap().label(), "Try again");
        e = day();
        e.reach = Reach::Connected;
        let d = docker_facts();
        let v = steps(Seen {
            cli: Some(Path::new("/x/doze")),
            engine: &e,
            docker: Some(&d),
        });
        assert_eq!(v[0].detail, "/x/doze");
        assert_eq!(v[1].state, State::Done);
        assert!(v[1].detail.contains("was not woken"), "{}", v[1].detail);
        // Docker not pointed here is no failure: Doze runs containers itself (owner, 2026-12-09).
        assert_eq!(v[2].state, State::Done);
        assert_eq!(v[2].detail, "docker is not pointed here; none is needed");
        assert_eq!(v[2].offer, None);
        assert!(finished(&v), "nothing left that can be done");
    }

    #[test]
    fn it_is_finished_when_all_that_can_be_done_is_done() {
        let mut e = day();
        e.reach = Reach::Connected;
        let mut d = docker_facts();
        d.default_socket.holder = doze_containers_view::docker::Holder::Doze;
        let v = steps(Seen {
            cli: Some(Path::new("/x/doze")),
            engine: &e,
            docker: Some(&d),
        });
        assert_eq!(v[2].detail, "docker → Doze");
        assert!(finished(&v));
    }
}
