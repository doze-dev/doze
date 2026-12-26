//! What doze put on this machine that needs root to take away, part by part, as data: the names' set-up, this home's own
//! routes and trust, and the link on the `PATH`. `doze dns-setup --uninstall` and `doze uninstall` run the same parts,
//! each under its own one password.

use crate::Machine;
use crate::repair_parts::link_is_ours;
use doze_names::Error;
use doze_names::setup::{Plan, Shell, shell_quote};
use std::path::{Path, PathBuf};

/// The link that puts doze on the `PATH`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Where it is (`/usr/local/bin/doze`).
    pub at: PathBuf,
    /// Where it leads.
    pub to: PathBuf,
}

/// The link, when doze made it for the program `own`: another program's, another doze's and Homebrew's are not ours.
/// With `gone`, one that leads to a doze that is no longer there is (an uninstall that was interrupted left it).
#[must_use]
pub fn link(m: &Machine, own: &Path, gone: bool) -> Option<Link> {
    let at = m.paths().path_link.clone();
    link_is_ours(&at, own, gone).map(|to| Link { at, to })
}

impl Link {
    /// Root's script that removes it, unless it leads elsewhere by then.
    #[must_use]
    pub fn plan(&self) -> Plan {
        let at = shell_quote(&self.at.display().to_string());
        let to = shell_quote(&self.to.display().to_string());
        Plan::root(
            format!("remove the link {}", crate::shown(&self.at)),
            Shell::Sh,
            format!("if [ \"$(readlink {at})\" = {to} ]; then rm -f {at}; fi\n"),
        )
    }
}

/// `doze dns-setup --uninstall` in one plan: the names' set-up, and the link when it is this doze's.
///
/// # Errors
/// The set-up's removal could not be planned.
pub fn names(m: &Machine, own: Option<&Path>) -> Result<Plan, Error> {
    let setup = m.setup.uninstall_plan()?;
    let link = own.and_then(|own| link(m, own, false)).map(|l| l.plan());
    let both = crate::repair::combine(std::iter::once(&setup).chain(&link));
    Ok(both.unwrap_or(setup))
}

/// The parts as one script in which each runs whatever came of the one before, for one password. A part that fails is told
/// on stderr and ends the script with an error, once all have run. `last`, when given, runs only when none failed.
#[must_use]
pub fn each(parts: &[Plan], last: Option<&Plan>) -> Option<Plan> {
    let all: Vec<&Plan> = parts.iter().chain(last).collect();
    let mut whole = crate::repair::combine(all.iter().copied())?;
    if whole.shell == Shell::PowerShell {
        return Some(whole);
    }
    let mut script = String::from("failed=0\n");
    for p in parts.iter().filter(|p| !p.script.trim().is_empty()) {
        // Not `( … ) || …`: a shell does not stop at an error inside that.
        script.push_str(&format!(
            "(\n{}\n)\n[ $? -eq 0 ] || failed=1\n",
            p.script.trim_end()
        ));
    }
    if let Some(last) = last {
        script.push_str(&format!(
            "if [ $failed -eq 0 ]; then\n(\n{}\n)\n[ $? -eq 0 ] || failed=1\nfi\n",
            last.script.trim_end()
        ));
    }
    script.push_str("exit $failed\n");
    whole.script = if all.iter().all(|p| p.script.trim().is_empty()) {
        String::new()
    } else {
        script
    };
    Some(whole)
}

#[cfg(all(test, unix))]
#[path = "leaving_tests.rs"]
mod tests;
