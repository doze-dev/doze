//! What of the set-up is on this machine, for a program about to take it away: a look at files (on Windows at the name
//! rules), without privilege. And the part of the removal that is one home's alone, for a home whose machine set-up is
//! another's to keep.

use super::{Os, Plan, Setup, hosts, trust, windows};
use crate::ca::{Ca, ca_dir};
use crate::routes::Routes;
use std::path::PathBuf;

impl Setup {
    /// Whether anything that an install wrote is here, whole or in part.
    #[must_use]
    pub fn remains(&self) -> bool {
        let p = &self.paths;
        let any = |files: &[&PathBuf]| files.iter().any(|f| f.exists());
        match self.os {
            Os::Mac => {
                any(&[&p.launchd_job, &p.fixd_job, &p.old_launchd_job, &p.helper])
                    || crate::here::routed(&p.resolver_dir)
            }
            Os::Linux => {
                any(&[
                    &p.sysctl,
                    &p.zone_unit,
                    &p.netd_unit,
                    &p.netd_program,
                    &p.dnsmasq_dir.join("doze.conf"),
                ]) || hosts::ours_in(&p.hosts)
            }
            Os::Windows => windows::Facts::read().has_ours(),
            Os::Other => false,
        }
    }

    /// The domains this home routes, and whether its certificate authority, or one it replaced, is trusted here.
    #[must_use]
    pub fn home_remains(&self) -> (Vec<String>, bool) {
        let trusted = Ca::probe(&ca_dir(&self.home))
            .ok()
            .flatten()
            .is_some_and(|ca| {
                crate::trust_store::ca_trusted(&ca).0
                    || ca
                        .previous()
                        .iter()
                        .any(|fp| crate::trust_store::fingerprint_trusted(Some(&ca), fp))
            });
        (Routes::open(&self.home).recorded(), trusted)
    }

    /// The script that takes away only what this home has on the machine: its domains' routes and its authority's trust.
    /// `None` when it has nothing there.
    #[must_use]
    pub fn home_plan(&self) -> Option<Plan> {
        let (lines, before) = trust::cleanup_script(self.os, &self.home);
        if lines.is_empty() && before.trim().is_empty() {
            return None;
        }
        let shell = match self.os {
            Os::Windows => super::Shell::PowerShell,
            _ => super::Shell::Sh,
        };
        Some(Plan {
            as_user_before: before,
            ..Plan::root(
                "remove this doze home's domains' routes and its certificate authority",
                shell,
                lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
            )
        })
    }
}
