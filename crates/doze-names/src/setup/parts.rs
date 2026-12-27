//! A plan's parts run in their order, whoever asks for the password: the one place that says a trust is set after root's
//! part and a removal of trust before it, for every program that runs a setup its own way (doze's sudo or prompt, dzc's
//! sudo, a test's recorder).

use super::{Plan, UserPart, UserRefused};

/// Why a privileged script did not run, or did not finish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The person closed the prompt (or said no to sudo).
    Cancelled,
    /// There is no way to ask for root here.
    Unsupported,
    /// macOS's own dialog for a person's part (the certificate authority's trust) was cancelled: what to say, and
    /// whether root's part had run (a trust is set after it; a removal of trust comes before it, so nothing ran).
    Dialog { why: String, after_root: bool },
    /// Root's part never began, for sudo refused the password or the person, or a person's part before it failed: why.
    NotBegun(String),
    /// It ran and failed; what it said.
    Failed(String),
    /// Root's part ran, and the certificate authority's trust after it could not be set (no screen to show macOS's dialog
    /// at, over ssh, or `security` failed): why. The names work; only https is refused.
    NotTrusted(String),
}

impl Refused {
    /// Whether nothing was done as root: the person said no, or could not be asked, or root's part never began.
    #[must_use]
    pub fn before_root(&self) -> bool {
        match self {
            Refused::Cancelled | Refused::Unsupported | Refused::NotBegun(_) => true,
            Refused::Dialog { after_root, .. } => !after_root,
            Refused::Failed(_) | Refused::NotTrusted(_) => false,
        }
    }

    /// Whether root's part had run: all that is missing is the trust.
    #[must_use]
    pub fn after_root(&self) -> bool {
        matches!(
            self,
            Refused::Dialog {
                after_root: true,
                ..
            } | Refused::NotTrusted(_)
        )
    }
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // The app tells a cancel from a failure by these words in the command's output (Go
            // `adminprompt.CancelledText`).
            Refused::Cancelled => f.write_str(CANCELLED),
            Refused::Unsupported => f.write_str(
                "no way to ask for an administrator's password here: run the command in a terminal",
            ),
            Refused::Dialog { why, .. }
            | Refused::NotBegun(why)
            | Refused::Failed(why)
            | Refused::NotTrusted(why) => f.write_str(why),
        }
    }
}

/// What a cancelled prompt says (Go `adminprompt.CancelledText`; the app reads it).
pub const CANCELLED: &str = "the administrator prompt was cancelled";

/// A plan's parts in their order: the person's removal of trust, root's script (only when it has one: a plan whose only
/// work is the person's raises no administrator prompt, only macOS's dialog), the person's trust. `person` runs a
/// part as the person, `root` the script as root; a part with nothing in it is not run.
pub fn run_parts(
    plan: &Plan,
    mut person: impl FnMut(UserPart, &str) -> Result<(), UserRefused>,
    root: impl FnOnce(&Plan) -> Result<(), Refused>,
) -> Result<(), Refused> {
    let mut part = |part: UserPart, after_root: bool| -> Result<(), Refused> {
        let script = part.of(plan);
        if script.trim().is_empty() {
            return Ok(());
        }
        person(part, script).map_err(|e| match e {
            UserRefused::Cancelled(_) => Refused::Dialog {
                why: e.to_string(),
                after_root,
            },
            _ if after_root => Refused::NotTrusted(e.to_string()),
            _ => Refused::NotBegun(e.to_string()),
        })
    };
    part(UserPart::Untrust, false)?;
    if !plan.script.trim().is_empty() {
        root(plan)?;
    }
    part(UserPart::Trust, true)
}

#[cfg(test)]
mod tests {
    use super::{Refused, run_parts};
    use crate::setup::{Plan, Shell, UserPart, UserRefused};

    fn plan(before: &str, script: &str, after: &str) -> Plan {
        Plan {
            what: "w".into(),
            shell: Shell::Sh,
            script: script.into(),
            as_user: after.into(),
            as_user_before: before.into(),
        }
    }

    /// A plan whose only work is the person's trust (the root is in the keychain, untrusted): the person's part runs,
    /// and no administrator prompt is raised for an empty root script.
    #[test]
    fn a_plan_with_only_the_persons_trust_runs_it_and_asks_no_admin_prompt() {
        let mut ran = Vec::new();
        let mut root = false;
        let out = run_parts(
            &plan("", "", "security add-trusted-cert -d x\n"),
            |p, s| {
                ran.push((p, s.to_owned()));
                Ok(())
            },
            |_| {
                root = true;
                Ok(())
            },
        );
        assert_eq!(out, Ok(()));
        assert!(!root, "no admin prompt for an empty root script");
        assert_eq!(
            ran,
            [(
                UserPart::Trust,
                "security add-trusted-cert -d x\n".to_owned()
            )]
        );
    }

    /// A trust that could not be set after root's part is not a setup that failed; one that could not be removed before
    /// it stopped everything.
    #[test]
    fn a_trust_that_fails_after_root_is_told_from_a_setup_that_failed() {
        for part in [UserPart::Untrust, UserPart::Trust] {
            for e in [
                UserRefused::NoDialog(part),
                UserRefused::Failed(part, "no".into()),
            ] {
                let mut root = false;
                let out = run_parts(
                    &plan("b", "r", "a"),
                    |p, _| if p == part { Err(e.clone()) } else { Ok(()) },
                    |_| {
                        root = true;
                        Ok(())
                    },
                );
                let refused = out.unwrap_err();
                assert_eq!(root, part == UserPart::Trust, "{part:?}");
                assert_eq!(refused.after_root(), root, "{refused:?}");
                assert_eq!(matches!(refused, Refused::NotTrusted(_)), root);
                assert_eq!(refused.before_root(), !root, "{refused:?}");
            }
        }
    }

    /// Every part in order; a cancelled trust dialog after root ran says so.
    #[test]
    fn parts_run_in_order_and_a_cancel_after_root_says_so() {
        let order = std::cell::RefCell::new(Vec::<String>::new());
        let out = run_parts(
            &plan("b", "r", "a"),
            |p, _| {
                order.borrow_mut().push(format!("{p:?}"));
                if p == UserPart::Trust {
                    Err(UserRefused::Cancelled(p))
                } else {
                    Ok(())
                }
            },
            |_| {
                order.borrow_mut().push("root".into());
                Ok(())
            },
        );
        assert_eq!(order.into_inner(), ["Untrust", "root", "Trust"]);
        assert!(
            matches!(
                out,
                Err(Refused::Dialog {
                    after_root: true,
                    ..
                })
            ),
            "{out:?}"
        );
    }
}
