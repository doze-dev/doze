//! A container that trusts the doze root: the two files bound read-only, the variables set unless the request set
//! them, nothing at all for a plan that was not asked, and the plan's wire form unchanged for one that was not.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use doze_runspec::trust::{BUNDLE_FILE, ROOT_FILE};
use doze_runspec::{ContainerRequest, Facts, GeneratedFile, Host, MountSource, RunPlan};

const ROOT: &str = "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n";

fn plan(env: &[&str]) -> RunPlan {
    let image = doze_oci::ImageConfig::parse(
        br#"{"architecture":"arm64","os":"linux","config":{"Cmd":["/bin/sh"]}}"#,
    )
    .unwrap();
    let request = ContainerRequest {
        env: env.iter().map(|e| (*e).to_owned()).collect(),
        ..ContainerRequest::default()
    };
    RunPlan::new(&image, &request, &Host::default(), Facts::default()).unwrap()
}

fn var<'a>(plan: &'a RunPlan, name: &str) -> Option<&'a str> {
    plan.process
        .env
        .iter()
        .find_map(|e| e.strip_prefix(name)?.strip_prefix('='))
}

#[test]
fn a_trusting_plan_binds_the_root_and_the_bundle_and_points_the_variables_at_them() {
    let p = plan(&[]).trusting(ROOT);
    assert_eq!(p.files.ca, ROOT);
    for (path, file) in [
        (ROOT_FILE, GeneratedFile::DozeCa),
        (BUNDLE_FILE, GeneratedFile::CaBundle),
    ] {
        let m = p
            .mounts
            .mounts
            .iter()
            .find(|m| m.destination == path)
            .unwrap();
        assert_eq!(m.source, MountSource::Generated(file));
        assert!(m.options.iter().any(|o| o == "ro"), "{path} read-only");
    }
    assert_eq!(var(&p, "SSL_CERT_FILE"), Some(BUNDLE_FILE));
    assert_eq!(var(&p, "REQUESTS_CA_BUNDLE"), Some(BUNDLE_FILE));
    assert_eq!(var(&p, "NODE_EXTRA_CA_CERTS"), Some(ROOT_FILE));
    // Asked twice, it is the same plan.
    assert_eq!(p.clone().trusting(ROOT), p);
}

#[test]
fn a_variable_the_request_sets_is_kept() {
    let p = plan(&["SSL_CERT_FILE=/mine.pem"]).trusting(ROOT);
    assert_eq!(var(&p, "SSL_CERT_FILE"), Some("/mine.pem"));
    assert_eq!(var(&p, "NODE_EXTRA_CA_CERTS"), Some(ROOT_FILE));
}

#[test]
fn a_plan_not_asked_to_trust_is_as_it_was_and_writes_no_ca() {
    let p = plan(&[]);
    assert_eq!(p.clone().trusting("  "), p);
    assert!(p.files.ca.is_empty());
    assert!(var(&p, "SSL_CERT_FILE").is_none());
    let wire = serde_json::to_string(&p.files).unwrap();
    assert!(!wire.contains("\"ca\""), "{wire}");
}
