//! The first-run checklist (`doze_desk::containers::first_run`): what the app checks to get containers ready, each
//! step with what it found. The window keeps it beside the status line (both read where docker points); Home draws
//! it (`library::first`) at the top of its scroll, and blocks nothing. A step that failed waits with "Try again";
//! one not built yet says so. "Put away" hides it for good.

use std::path::PathBuf;

use doze_desk::containers::first_run::{self, Seen, Step};
use gpui::{Context, Window};

use super::Root;
use crate::library::empty::Act;

/// The checklist while it shows.
#[derive(Debug, Default)]
pub(crate) struct First {
    /// The `doze` the app carries, as last looked for.
    cli: Option<PathBuf>,
    pub(crate) steps: Vec<Step>,
}

impl First {
    /// Looks for the app's own `doze` (a path check; it runs nothing).
    pub(crate) fn look() -> First {
        First {
            cli: crate::facts::find_doze(),
            steps: Vec::new(),
        }
    }
}

impl Root {
    /// The steps again, from what the line has read; Home is given them when they changed.
    pub(super) fn first_steps(&mut self, cx: &mut Context<Self>) {
        let engine = self.hub.engine();
        let docker = self.status.docker.clone();
        let Some(f) = self.status.first.as_mut() else {
            return;
        };
        let steps = first_run::steps(Seen {
            cli: f.cli.as_deref(),
            engine: &engine,
            docker: docker.as_ref(),
        });
        if steps == f.steps {
            return;
        }
        f.steps.clone_from(&steps);
        self.library.update(cx, |l, cx| {
            l.first = steps;
            l.refresh(cx);
        });
    }

    /// A button on the checklist.
    pub(super) fn first_act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            // Looks again for the app's `doze` and where docker points now; the hub keeps looking for the engine by
            // itself.
            Act::Again => {
                self.status.first = Some(First::look());
                self.status.docker_asked = false;
                self.status_tick(cx);
            }
            Act::ShowHow => self.show_containers("engine", "", window, cx),
            // The one-password setup, as Needs you's machine fix runs it.
            Act::SetUp => window.dispatch_action(Box::new(crate::actions::RepairMachine), cx),
            Act::Details => {
                self.open_settings(Some(crate::settings::Section::Machine), false, window, cx)
            }
        }
    }

    /// A shot of the checklist: shown as on a first run, whatever the prefs say.
    #[cfg(feature = "capture")]
    pub(crate) fn first_run_shot(&mut self, cx: &mut Context<Self>) {
        self.status.first = Some(First::look());
        self.status_tick(cx);
    }
}
