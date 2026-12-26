//! The repair (`doze doctor --fix`, the app's Settings › Machine › Repair): whatever the checks found missing, the
//! zone's setup and the stack's domains, as **one** script under **one** prompt. Go asked once per part; a person asked
//! twice in a row learns to type the password without reading what it is for.
//!
//! The parts are the same plans `doze dns-setup` and `doze trust` run on their own, so the words, the script and the
//! report come from one place. The caller runs [`Repair::one`] its own way and then calls [`Repair::after`].

use crate::domains::StackDomains;
use crate::{Machine, names};
use doze_names::Error;
use doze_names::routes::Routes;
use doze_names::setup::trust::TrustRequest;
use doze_names::setup::{Plan, Shell};
use doze_names::trust_store::domain_routed;
use std::time::Duration;

/// How the repair names the authority in what it cannot do.
pub(crate) const AUTHORITY: &str = "the certificate authority";
/// The same for the names.
const NAMES: &str = "the .doze names";

/// Which part of the machine a part of the repair sets up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The `.doze` zone (what `doze dns-setup` does).
    Names,
    /// https:// for the zone's names: the machine's authority trusted (also part of `doze dns-setup`).
    Https,
    /// The stack's domains and the authority (what `doze trust` does).
    Domains,
    /// Earlier doze certificates still trusted whose key is gone (what `doze trust --forget` does).
    Forget,
    /// The app's own doze put on the `PATH` (`/usr/local/bin/doze`), when the app asks for it.
    Link,
}

/// One part of the repair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub kind: Kind,
    pub plan: Plan,
}

/// What the repair will do.
#[derive(Debug)]
pub struct Repair {
    pub parts: Vec<Part>,
    /// Routes the stack wants that another program on the machine owns: never touched, said.
    pub foreign: Vec<String>,
    /// What cannot be repaired here and why (the zone cannot be set up on this system, the authority is broken): said,
    /// and the rest is still repaired.
    pub cannot: Vec<String>,
    requests: Vec<TrustRequest>,
    /// The program the link puts on the `PATH`, when the caller asked for one.
    pub link: Option<std::path::PathBuf>,
    /// The authority's folder, when the script trusts an authority not made yet: [`Repair::prepare`] makes it.
    make_ca: Option<std::path::PathBuf>,
    /// The earlier certificates the forget part removes: their files are written by [`Repair::prepare`].
    forget: Vec<doze_names::trust_store::Orphan>,
    /// Why it is not known which certificates are earlier ones, when it is not: none is removed then. No failure, for all
    /// else works.
    pub(crate) unread: Option<crate::Unread>,
}

/// What the repair is planned for beyond the machine: the stacks whose domains it sets up, and the program it puts on
/// the `PATH`.
#[derive(Debug, Default)]
pub struct With<'a> {
    pub stacks: Vec<&'a StackDomains>,
    pub link: Option<&'a std::path::Path>,
}

/// The repair for what is missing on `m` for `stack`: nothing when everything is in place.
pub fn plan(m: &Machine, stack: Option<&StackDomains>) -> Repair {
    plan_with(
        m,
        &With {
            stacks: stack.into_iter().collect(),
            link: None,
        },
    )
}

/// The repair for what is missing on `m` for every stack in `w`, and the link it asks for: nothing when everything
/// is in place. A part that cannot be planned does not stop the others.
pub fn plan_with(m: &Machine, w: &With<'_>) -> Repair {
    let (mut parts, mut cannot) = (Vec::new(), Vec::new());
    if !m.zone_off && (!names::set_up(m) || m.setup.fixd_missing()) {
        match m.setup.install_plan() {
            Ok(Some(plan)) => parts.push(Part {
                kind: Kind::Names,
                plan,
            }),
            Ok(None) => {}
            Err(e) => cannot.push(format!("{NAMES}: {e}")),
        }
    }
    let crate::repair_parts::Domains { foreign, requests } =
        crate::repair_parts::domains(m, &w.stacks, (&mut parts, &mut cannot));
    // https for the zone, unless a domains' part trusts the authority already (the same root, one line).
    let domains_trust = requests.iter().any(|r| r.ca.is_some());
    let mut make_ca = None;
    // A broken authority serves no name, domain or not: said even for a stack without domains, never "nothing to do".
    if !m.zone_off
        && !cannot.iter().any(|c| c.starts_with(AUTHORITY))
        && let crate::https::Https::Broken(why) = crate::https::Https::probe(m)
    {
        cannot.push(format!(
            "{AUTHORITY}: {why} ({})",
            m.setup.by.fix_rotate(m.home())
        ));
    }
    if !domains_trust && let Some((plan, make)) = crate::https::plan(m) {
        if make {
            make_ca = Some(doze_names::ca::ca_dir(m.home()));
        }
        parts.push(Part {
            kind: Kind::Https,
            plan,
        });
    }
    let (mut forget, unread) = match crate::https::orphans(m) {
        Ok(found) => (found, None),
        Err(why) => (Vec::new(), Some(why)),
    };
    match doze_names::setup::forget::plan(m.setup.os, m.home(), &forget) {
        Some(plan) => parts.push(Part {
            kind: Kind::Forget,
            plan,
        }),
        None => forget.clear(),
    }
    parts.extend(
        w.link
            .and_then(|own| crate::repair_parts::link(m.setup.os, own)),
    );
    Repair {
        parts,
        foreign,
        cannot,
        requests,
        link: w.link.map(std::path::Path::to_path_buf),
        make_ca,
        forget,
        unread,
    }
}

impl Repair {
    /// Why https cannot be set up here (the authority is there and cannot be used), when that is so. Everything else
    /// of the repair can still run.
    #[must_use]
    pub fn https_cannot(&self) -> Option<&str> {
        self.cannot
            .iter()
            .map(String::as_str)
            .find(|c| c.starts_with(AUTHORITY))
    }

    /// Why the `.doze` names cannot be set up here, when that is so.
    #[must_use]
    pub fn names_cannot(&self) -> Option<&str> {
        self.cannot
            .iter()
            .map(String::as_str)
            .find(|c| c.starts_with(NAMES))
    }

    /// Whether there is nothing to do.
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// What must be in place before the script runs, done as the person: the authority the script trusts, made when
    /// there is none (files under the doze home), and the https part planned again for it: the script then checks the
    /// root's bytes before each step that uses it, which a plan made before the root existed could not. A dry run
    /// skips this and changes nothing.
    pub fn prepare(&mut self, m: &Machine) -> Result<(), Error> {
        if !self.forget.is_empty() {
            doze_names::setup::forget::write_files(m.home(), &self.forget)?;
        }
        if let Some(dir) = self.make_ca.take() {
            doze_names::ca::Ca::load_or_create(&dir)?;
            let again = crate::https::plan(m).map(|(plan, _)| plan);
            self.parts
                .retain(|p| p.kind != Kind::Https || again.is_some());
            if let Some(plan) = again
                && let Some(part) = self.parts.iter_mut().find(|p| p.kind == Kind::Https)
            {
                part.plan = plan;
            }
        }
        Ok(())
    }

    /// Every part as one script under one prompt; `None` when there is nothing to do.
    pub fn one(&self) -> Option<Plan> {
        combine(self.parts.iter().map(|p| &p.plan))
    }

    /// What the person owns, put in step with what the script did: stale routes that are gone leave the record, and
    /// rotated-out authorities no longer trusted are forgotten. Then, for the zone, waits (up to `wait`) for the
    /// network daemon launchd starts a beat after the script returns. Says what is still missing, if anything.
    pub fn after(&mut self, m: &Machine, wait: Duration) -> Result<Vec<String>, Error> {
        self.settle(m, wait, true)
    }

    /// [`Repair::after`] for a run whose trust dialog the person closed: what root did is put in step, and there is no
    /// waiting for a trust that was refused (the cancel says what stands).
    pub fn after_cancelled(&mut self, m: &Machine, wait: Duration) -> Result<Vec<String>, Error> {
        self.settle(m, wait, false)
    }

    fn settle(
        &mut self,
        m: &Machine,
        wait: Duration,
        trust_ran: bool,
    ) -> Result<Vec<String>, Error> {
        let mut missing = Vec::new();
        if !self.forget.is_empty() {
            doze_names::setup::forget::remove_files(m.home());
        }
        // A trust set as the person: macOS answers for it a moment late, so it is asked again before it is called
        // missing (and before rotated-out roots are judged), and when it still is not trusted the words say that the
        // dialog was answered and macOS still refuses.
        if trust_ran
            && self.parts.iter().any(|p| !p.plan.as_user.trim().is_empty())
            && let Ok(Some(ca)) = doze_names::ca::Ca::probe(&doze_names::ca::ca_dir(m.home()))
            && !doze_names::trust_store::settle_trusted(
                &ca,
                wait.min(doze_names::setup::trust::TRUST_SETTLE),
            )
        {
            missing.push(format!(
                "{}: {}",
                crate::https::NAME,
                trust_not_taken(&ca, m.setup.by.fix_https())
            ));
        }
        for req in &mut self.requests {
            if let Some(home) = &req.home {
                let routes = Routes::open(home);
                for d in req.prune.iter().filter(|d| !domain_routed(d).0) {
                    routes.removed(d)?;
                }
            }
            if let Some(ca) = &mut req.ca {
                ca.forget_untrusted_previous()?;
            }
        }
        let start = std::time::Instant::now();
        let names = self.parts.iter().any(|p| p.kind == Kind::Names);
        while names && !names::set_up(m) && start.elapsed() < wait {
            std::thread::sleep(Duration::from_millis(150));
        }
        if names && m.setup.fixd_missing() {
            missing.push(
                "doze's repair helper is not in place: its launchd job is not there".to_owned(),
            );
        }
        if names && !names::set_up(m) {
            missing.push(format!(
                "the .doze names are not in place: the network daemon did not come up (see {})",
                crate::shown(&m.paths().helper_log)
            ));
        }
        Ok(missing)
    }
}

/// What is said when the trust step ran as the person (macOS's dialog was answered, `security` said nothing was wrong)
/// and macOS still does not trust the root.
/// `fix`: the command that tries again.
pub fn trust_not_taken(ca: &doze_names::ca::Ca, fix: &str) -> String {
    format!(
        "the trust step ran as you and macOS's dialog was answered, but macOS still does not trust {} ({}): \
         `security verify-cert -L -l -q -p basic -c {}` (the check doze makes) refuses it — open Keychain Access › System, find that certificate and set \
         Trust to Always Trust, or run {fix} again",
        ca.common_name(),
        ca.fingerprint().get(..12).unwrap_or_default(),
        crate::shown(&ca.root_path())
    )
}

/// Plans of one shell as one: each part in its own subshell (sh) or script block (PowerShell), so one part's `set -e`
/// or variables do not leak into the next, and a failing part stops the run.
pub fn combine<'a>(plans: impl IntoIterator<Item = &'a Plan>) -> Option<Plan> {
    let plans: Vec<&Plan> = plans.into_iter().collect();
    let (first, rest) = plans.split_first()?;
    // One script runs in one shell: plans of different shells are never combined (they cannot come from one system).
    if rest.iter().any(|p| p.shell != first.shell) {
        return None;
    }
    if rest.is_empty() {
        return Some((*first).clone());
    }
    let shell = first.shell;
    let what = plans
        .iter()
        .map(|p| p.what.trim_end_matches('.'))
        .collect::<Vec<_>>()
        .join("; and ");
    let script = join(shell, plans.iter().map(|p| p.script.as_str()));
    let as_user = join(shell, plans.iter().map(|p| p.as_user.as_str()));
    let as_user_before = join(shell, plans.iter().map(|p| p.as_user_before.as_str()));
    Some(Plan {
        what,
        shell,
        script,
        as_user,
        as_user_before,
    })
}

/// Parts' scripts as one, each in its own subshell or script block; a part with nothing in it adds nothing, and
/// nothing at all is the empty script (a repair whose root part is empty asks for no password).
fn join<'a>(shell: Shell, parts: impl Iterator<Item = &'a str>) -> String {
    let parts: Vec<&str> = parts.filter(|s| !s.trim().is_empty()).collect();
    if parts.is_empty() {
        return String::new();
    }
    let mut script = String::new();
    match shell {
        Shell::Sh => {
            script.push_str("set -e\n");
            for p in &parts {
                script.push_str("(\n");
                script.push_str(p.trim_end_matches('\n'));
                script.push_str("\n)\n");
            }
        }
        Shell::PowerShell => {
            script.push_str("$ErrorActionPreference = 'Stop'\n");
            for p in &parts {
                script.push_str("& {\n");
                script.push_str(p.trim_end_matches('\n'));
                script.push_str("\n}\n");
            }
        }
    }
    script
}

#[cfg(test)]
#[path = "repair_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "trust_table_tests.rs"]
mod trust_table;

#[cfg(test)]
#[path = "unread_tests.rs"]
mod unread;
