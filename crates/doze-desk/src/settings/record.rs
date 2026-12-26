//! Hands for tests: they only record what they were asked, and every process they stop is gone at once. Nothing
//! runs on the machine.

use std::path::Path;

use super::repair::{Fail, Hands};

#[derive(Debug, Default)]
pub(crate) struct Record {
    pub(crate) asked: Vec<String>,
    /// The administrator prompt is closed.
    pub(crate) cancel: bool,
    /// A doze command fails, saying this.
    pub(crate) fail: Option<String>,
    /// macOS's dialog for a script as the person is closed.
    pub(crate) cancel_as_user: bool,
    /// Processes whose number another one has by now.
    pub(crate) reused: Vec<u32>,
    /// They do not end when asked to.
    pub(crate) stubborn: bool,
}

/// The mark a test's process has.
pub(crate) fn mark_of(pid: u32) -> String {
    format!("{pid}.5")
}

impl Hands for Record {
    fn doze(&mut self, dir: Option<&Path>, args: &[String]) -> Result<(), Fail> {
        let at = dir
            .map(|d| format!(" in {}", d.display()))
            .unwrap_or_default();
        self.asked.push(format!("doze {}{at}", args.join(" ")));
        match &self.fail {
            Some(why) => Err(Fail::Failed(why.clone())),
            None => Ok(()),
        }
    }
    fn admin(&mut self, what: &str, script: &str) -> Result<(), Fail> {
        self.asked.push(format!("admin {what}: {script}"));
        if self.cancel {
            Err(Fail::Cancelled)
        } else {
            Ok(())
        }
    }
    fn as_user(&mut self, what: &str, script: &str) -> Result<(), Fail> {
        self.asked.push(format!("as you {what}: {script}"));
        if self.cancel_as_user {
            Err(Fail::Cancelled)
        } else {
            Ok(())
        }
    }
    fn terminate(&mut self, pid: u32) -> Result<(), Fail> {
        self.asked.push(format!("term {pid}"));
        Ok(())
    }
    fn kill(&mut self, pid: u32) -> Result<(), Fail> {
        self.asked.push(format!("kill {pid}"));
        Ok(())
    }
    fn mark(&mut self, pid: u32) -> Option<String> {
        if self.reused.contains(&pid) {
            return Some("another".to_owned());
        }
        let asked = self.asked.contains(&format!("term {pid}"));
        (self.stubborn || !asked).then(|| mark_of(pid))
    }
    fn pause(&mut self) {}
    fn remove_dir(&mut self, dir: &Path) -> Result<(), Fail> {
        self.asked.push(format!("rm {}", dir.display()));
        Ok(())
    }
}

/// Repair, step by step (Go `repairSteps`, `repair`).
mod repair_tests {

    use super::Record;
    use crate::settings::machine::{PATH_LINK, Part};
    use crate::settings::repair::{Fail, Outcome, doze_outcome, run, steps, steps_with};
    fn part(section: &'static str, name: &str, ok: bool) -> Part {
        Part {
            section,
            name: name.into(),
            ok,
            fix: if ok { String::new() } else { "x".into() },
            ..Part::default()
        }
    }

    /// Doctor's line for shop's route: it names the stack it is about.
    fn shop_route() -> Part {
        Part {
            stacks: vec!["/work/shop".into()],
            ..part("domains", "route shop.test", false)
        }
    }

    #[test]
    fn one_step_heals_everything_it_can() {
        let parts = [
            part("names", "network", false),
            shop_route(),
            part("app", "doze on PATH", false),
        ];
        let own = std::path::Path::new("/x/Doze.app/Contents/MacOS/doze");
        // One step, one password: the names, every stack doctor reports on and the PATH link in one doze dns-setup.
        let s = steps_with(&parts, Some(own), false);
        assert_eq!(s.len(), 1);
        assert_eq!(
            s[0].args,
            [
                "dns-setup",
                "--all-stacks",
                "--link-path",
                "/x/Doze.app/Contents/MacOS/doze"
            ]
        );
        // With the names switched off there is no zone to set up: each stack's doze trust, and the app's own link.
        let s = steps_with(&parts, Some(own), true);
        let what: Vec<&str> = s.iter().map(|s| s.what.as_str()).collect();
        assert_eq!(what, ["shop's domains", "put doze on your PATH"]);
        assert_eq!(s[0].args, ["trust"]);
        assert_eq!(
            s[1].script,
            format!(
                "mkdir -p /usr/local/bin\nln -sf '/x/Doze.app/Contents/MacOS/doze' {PATH_LINK}"
            )
        );
        // With no stack declaring domains, stale routes are pruned by the app itself.
        let stale = [part("domains", "stale route old.test", false)];
        let s = steps(&stale, None);
        assert!(s.len() == 1 && s[0].prune);
        assert!(steps(&[part("names", "network", true)], None).is_empty());
        // The names alone, or an earlier certificate to tidy: doze dns-setup, the whole repair with no stack.
        let s = steps_with(&[part("names", "network", false)], None, false);
        assert_eq!(
            s.iter().map(|s| s.args.clone()).collect::<Vec<_>>(),
            [["dns-setup"]]
        );
        let tidy = Part {
            attention: true,
            fix: "doze trust --forget ab".into(),
            ..part("names", "earlier certificate", true)
        };
        assert_eq!(steps_with(&[tidy], None, false)[0].args, ["dns-setup"]);
    }

    #[test]
    fn runs_in_order_and_stops_at_a_cancel_or_a_failure() {
        let parts = [part("names", "network", false), shop_route()];
        let mut s = steps_with(&parts, None, true);
        s.insert(0, steps_with(&parts[..1], None, false).remove(0));
        let mut hands = Record::default();
        let out = run(&s, &mut hands, &mut |_| Ok(()));
        assert_eq!(out, Outcome::Done);
        assert_eq!(hands.asked, ["doze dns-setup", "doze trust in /work/shop"]);
        let mut failing = Record {
            fail: Some("no network".into()),
            ..Record::default()
        };
        let out = run(&s, &mut failing, &mut |_| Ok(()));
        assert_eq!(
            out.words(&[]).0,
            "setting up everything doze sets up on this Mac, under one password failed: no network"
        );
        assert_eq!(failing.asked.len(), 1);
        assert_eq!(run(&[], &mut hands, &mut |_| Ok(())), Outcome::Nothing);
        let still = [part("names", "network", false)];
        assert_eq!(
            Outcome::Done.words(&still).0,
            "repaired what could be; still missing: network"
        );
        assert_eq!(Outcome::Done.words(&[]).0, "this machine is set up");
    }

    #[test]
    fn a_doze_commands_output_says_how_it_went() {
        assert_eq!(doze_outcome(true, "anything"), Ok(()));
        assert_eq!(
            doze_outcome(false, "x\ndoze: the administrator prompt was cancelled\n"),
            Err(Fail::Cancelled)
        );
        assert_eq!(
            doze_outcome(false, "setting up\nresolver: permission denied\n"),
            Err(Fail::Failed("resolver: permission denied".into()))
        );
    }

    /// What the app saw on 2026-11-28: the error first, then the checks made after the run, the last a pass. The
    /// sheet quotes the error, never a ✓ line.
    #[test]
    fn a_failed_runs_words_quote_its_error_not_a_check_line() {
        let out = "macOS asks for your password in its own dialog: trusting doze's certificate authority\n\
                   error[DZ0406]: setup ran, but names: https is still not in place\n\
                   ✗ names: https · doze local CA is not trusted here\n\
                   ✓ names: front door · doze (pid 18499) is serving port-less http:// names\n";
        let Err(Fail::Failed(why)) = doze_outcome(false, out) else {
            panic!("a failure");
        };
        let (words, bad) = Outcome::Failed {
            what: "the .doze names".into(),
            why,
        }
        .words(&[]);
        assert!(bad);
        assert_eq!(
            words,
            "setting up the .doze names failed: setup ran, but names: https is still not in place (DZ0406)"
        );
        assert_eq!(
            doze_outcome(false, "✓ a\n✗ b\n✓ c\n"),
            Err(Fail::Failed("✗ b".into()))
        );
    }
}
