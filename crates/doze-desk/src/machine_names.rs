//! What the app reads of the machine's names, read-only: whether a stack's own domains are set up here, as doctor
//! says it (`doze --json doctor`'s domain lines, each naming the stacks it is about).
//!
//! Nothing here looks at the machine itself: the verdict and its fix are doctor's. (A URL is
//! doze-names' `Peek`, which the daemon puts in each instance's view; nothing here builds one.) Setting up is `doze
//! trust`, which the page offers to copy.

use crate::library::{Check, Doctor};
use crate::view::StackView;

/// The stack page's setup banner (Go `view.Setup`): what is not reachable here yet, what is missing, and the command.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct Setup {
    pub text: String,
    pub detail: String,
    pub command: String,
    /// The app can ask for the password here, so it offers Set up the machine (Go `Prompt`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub prompt: bool,
}

/// The banner for the stack `st` when doctor says its domains are not all set up here: the domain lines doctor
/// wrote about this stack (`Check::stacks` names its folder) that are not in place, and the fix doctor named. `None`
/// when doctor named none failing. The verdict and the command are doctor's (Go `setupFor`).
#[must_use]
pub fn setup_of(st: &StackView, doctor: &Doctor) -> Option<Setup> {
    let mine = |c: &&Check| c.section == "domains" && c.stacks.iter().any(|s| same_dir(s, st));
    let lines: Vec<&Check> = doctor.checks.iter().filter(mine).collect();
    // Missing is what doctor gave a fix for; a line it could not check yet (the authority before the stack is up) is not.
    let missing: Vec<&Check> = lines
        .iter()
        .copied()
        .filter(|c| !c.ok && !c.fix.is_empty())
        .collect();
    let first = missing.first()?;
    let routes: Vec<&str> = lines
        .iter()
        .filter_map(|c| c.name.strip_prefix("route "))
        .collect();
    let text = match routes.as_slice() {
        [] => "this stack's domains are not reachable here yet".to_owned(),
        [one] => format!("{one} is not reachable here yet"),
        many => format!("{} are not reachable here yet", many.join(", ")),
    };
    let names: Vec<&str> = missing.iter().map(|c| c.name.as_str()).collect();
    Some(Setup {
        text,
        detail: format!("missing: {} · one admin prompt", names.join(", ")),
        command: first.fix.clone(),
        prompt: false,
    })
}

/// The same project folder: doctor keys a stack by its folder with links resolved, the app may not.
fn same_dir(doctors: &str, st: &StackView) -> bool {
    doctors == st.dir || st.folder.is_at(doctors)
}

#[cfg(test)]
mod tests {
    use super::setup_of;
    use crate::StackView;
    use crate::library::{Check, Doctor};

    fn line(name: &str, ok: bool, stacks: &[&str]) -> Check {
        Check {
            name: name.into(),
            ok,
            fix: if ok {
                String::new()
            } else {
                "doze trust".into()
            },
            section: "domains",
            stacks: stacks.iter().map(|s| (*s).to_owned()).collect(),
            ..Check::default()
        }
    }

    #[test]
    fn the_setup_banner_is_doctors_lines_about_this_stack() {
        let d = Doctor {
            checks: vec![
                line("route dev.acme.com", false, &["/p/acme"]),
                line("route shop.test", true, &["/p/shop"]),
                line("certificate authority", true, &["/p/acme", "/p/shop"]),
                line("stale route old.test", false, &[]),
            ],
        };
        let at = |dir: &str| {
            let mut st = StackView::new(doze_projects::StackKey::new("/h/projects/x"));
            dir.clone_into(&mut st.dir);
            setup_of(&st, &d)
        };
        let s = at("/p/acme").unwrap_or_default();
        assert_eq!(s.text, "dev.acme.com is not reachable here yet");
        assert_eq!(s.detail, "missing: route dev.acme.com · one admin prompt");
        assert_eq!(s.command, "doze trust", "doctor's fix, as doctor named it");
        assert_eq!(at("/p/shop"), None, "its lines are all in place");
        assert_eq!(at("/p/other"), None, "doctor said nothing of it");
    }
}
