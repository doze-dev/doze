//! The machine's names as the stack page needs them (Go `setupFor`): whether a stack's domains are set up here, as
//! doctor said it (doctor owns the verdict and its fix: one-owner machine row 3). Read-only: the setup itself is `doze
//! trust`. Addresses are not here: the daemon sends each instance's (`open_url`), and `doze status` a stopped stack's.

use std::path::Path;

use doze_desk::StackView;
use doze_desk::machine_names::{self as names, Setup};
use gpui::Context;

use super::Facts;

impl Facts {
    /// The setup banner for `st`: doctor's lines about this stack that are not in place, with doctor's fix; `None`
    /// while they all are (or it has none), and while doctor's first answer is coming.
    pub(crate) fn setup(&mut self, st: &StackView, cx: &mut Context<Self>) -> Option<Setup> {
        let doctor = self.doctor(std::slice::from_ref(st), cx)?;
        names::setup_of(&st.dir, &doctor)
    }
}

impl Facts {
    /// The CLI is reading `dir`'s doze.hcl again (it was saved): whether it loads is not known yet.
    pub(crate) fn checking(&self, dir: &str) -> bool {
        self.asking.contains(Path::new(dir))
    }
}
