//! A container that trusts the doze root certificate, so `https://web.containers.doze` and `https://api.shop.doze`
//! are trusted from inside it as they are on the Mac (doze-containers INTEGRATION-PLAN W10, item 6 of the names
//! work). Off for a plain `docker run`; the engine turns it on for a container that asks (a label) and, later, for a
//! stack's containers.
//!
//! What it does to the plan: the root alone at [`ROOT_FILE`] (where Debian's and Alpine's `update-ca-certificates`
//! look), the system bundle at [`BUNDLE_FILE`] made again as the image's own bundle with the root after it (the agent
//! reads the image's file, so its roots are kept), and the variables clients read in place of a store:
//! `SSL_CERT_FILE` and `REQUESTS_CA_BUNDLE` (a whole bundle each) at the bundle, `NODE_EXTRA_CA_CERTS` (extra roots
//! only) at the root. A variable the request sets is left as it is. Both files are bound read-only.
//!
//! Not done: images whose store is elsewhere and not under `/etc/ssl/certs` (Fedora and RHEL keep theirs at
//! `/etc/pki/tls/certs/ca-bundle.crt`) get the variables, not the store; Java's keystore is not touched.

use crate::RunPlan;
use crate::mounts::{GeneratedFile, MountSource, PlannedMount};

/// The doze root, alone, in the container.
pub const ROOT_FILE: &str = "/usr/local/share/ca-certificates/doze.crt";
/// The system bundle Debian, Ubuntu and Alpine read, made again with the doze root in it.
pub const BUNDLE_FILE: &str = "/etc/ssl/certs/ca-certificates.crt";

fn bound(destination: &str, file: GeneratedFile) -> PlannedMount {
    PlannedMount {
        destination: destination.to_owned(),
        fstype: "bind".to_owned(),
        source: MountSource::Generated(file),
        options: vec!["rbind".to_owned(), "ro".to_owned(), "rprivate".to_owned()],
    }
}

impl RunPlan {
    /// The same plan, trusting `root_pem` (the doze root certificate, PEM). A plan that already trusts it, or whose
    /// request mounts something of its own at either file, keeps that.
    #[must_use]
    pub fn trusting(mut self, root_pem: &str) -> Self {
        if root_pem.trim().is_empty() || !self.files.ca.is_empty() {
            return self;
        }
        self.files.ca = root_pem.to_owned();
        for (path, file) in [
            (ROOT_FILE, GeneratedFile::DozeCa),
            (BUNDLE_FILE, GeneratedFile::CaBundle),
        ] {
            if !self.mounts.mounts.iter().any(|m| m.destination == path) {
                self.mounts.mounts.push(bound(path, file));
            }
        }
        for (name, value) in [
            ("SSL_CERT_FILE", BUNDLE_FILE),
            ("REQUESTS_CA_BUNDLE", BUNDLE_FILE),
            ("NODE_EXTRA_CA_CERTS", ROOT_FILE),
        ] {
            let set = self
                .process
                .env
                .iter()
                .any(|e| e.split_once('=').is_some_and(|(k, _)| k == name));
            if !set {
                self.process.env.push(format!("{name}={value}"));
            }
        }
        self
    }
}
