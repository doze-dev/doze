//! Version skew as the stack page needs it (doze-desk `skew`): whether the stack's daemon, or the `doze` the app runs,
//! is older than the doze the app carries. The daemon's doze is what it said in its hello on the hub's last connect
//! (`StackView::daemon`), so a new daemon is seen when it connects and nothing is polled. A stand-in `doze`
//! (`DOZE_APP_CLI`) is asked once, off the UI thread.

use std::path::PathBuf;

use doze_desk::StackView;
use doze_desk::skew::{self, Skew};
use gpui::{AsyncApp, Context, WeakEntity};

use super::{Facts, Mode};
use crate::aside::Aside as _;

/// The doze this app carries.
pub(crate) fn own() -> doze_control::Build {
    doze_cli::ctx::build()
}

impl Facts {
    /// The skew banner for `st`: the daemon's when it is older than the app, else the `doze` the app runs when that
    /// is. `None` before the daemon or the stand-in has said (a fixture has no stand-in).
    pub(crate) fn skew(&mut self, st: &StackView, cx: &mut Context<Self>) -> Option<Skew> {
        if st.running
            && let Some(said) = &st.daemon
            && let Some(found) = skew::daemon_skew(Some(said), &own(), "the app's")
        {
            return Some(found);
        }
        let Mode::Live(cli) = &self.mode else {
            return None;
        };
        let cli = cli.clone();
        match &self.cli_skew {
            Some(found) => found.clone(),
            None => {
                if let Some(program) = cli {
                    self.ask_cli_skew(program, cx);
                }
                None
            }
        }
    }

    /// Asks, off the UI thread, what the stand-in `program` is.
    fn ask_cli_skew(&mut self, program: PathBuf, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.skew_asked, true) {
            return;
        }
        let job = cx.background_executor().aside(move || {
            let me = std::env::current_exe().ok();
            if me.is_some_and(|m| skew::same_program(&m, &program)) {
                return None;
            }
            skew::cli_skew(&program, skew::ask(&program).as_ref(), &own())
        });
        cx.spawn(async move |this: WeakEntity<Facts>, cx: &mut AsyncApp| {
            let found = job.await;
            let _ = this.update(cx, |f, cx| {
                f.skew_asked = false;
                let changed = found.is_some();
                f.cli_skew = Some(found);
                if changed {
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
