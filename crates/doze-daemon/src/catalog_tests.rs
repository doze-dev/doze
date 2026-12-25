use super::config::unserved;
use super::*;
use doze_config::modules::ModuleInfo;

pub(crate) fn manifest(versions: &[&str]) -> Manifest {
    Manifest {
        engine: "x".into(),
        category: String::new(),
        title: String::new(),
        tagline: String::new(),
        versions: versions.iter().map(|v| v.to_string()).collect(),
        exact_dots: 1,
        default_port: 5432,
        boot_budget_ms: None,
        supervised: true,
        backend_socket: None,
        caps: 0,
        schema: Default::default(),
        example: String::new(),
        console: None,
        actions: vec![],
        targets: vec![],
        description: None,
        homepage: None,
        source: None,
        example_label: None,
        default_version: None,
        client: None,
        detect: None,
    }
}

#[test]
fn what_the_config_needs_is_what_the_manifest_says() {
    assert_eq!(
        info(&manifest(&["16", "17"])),
        ModuleInfo {
            versionless: false,
            default_port: 5432,
            supervised: true
        }
    );
    assert!(info(&manifest(&[])).versionless);
}

#[test]
fn a_version_is_served_when_it_is_a_major_or_under_one() {
    let m = manifest(&["16", "17"]);
    assert!(supports("pg", &m, "17").is_ok());
    assert!(supports("pg", &m, "16.4").is_ok());
    assert!(
        supports("pg", &m, "").is_ok(),
        "no version: the module's default"
    );
    let e = supports("pg", &m, "170").unwrap_err();
    assert!(e.contains("serves 16, 17"), "{e}");
    assert!(supports("pg", &m, "1").is_err());
    assert!(
        supports("v", &manifest(&[]), "9").is_ok(),
        "versionless takes what doze-config allows"
    );
}

/// D1 audit item 11: a failed lookup of a second build says why it failed; a major no build serves keeps the list.
#[test]
fn a_failed_lookup_of_a_majors_build_says_why() {
    let refused = supports("pg", &manifest(&["16", "17"]), "14").unwrap_err();
    assert_eq!(
        unserved(
            "pg",
            "14",
            refused.clone(),
            Some("fetching module index doze/pg/index.yaml: no DNS answer")
        ),
        "pg \"14\": the pg build for 14 could not be had: fetching module index doze/pg/index.yaml: no DNS answer"
    );
    assert_eq!(
        unserved("pg", "14", refused.clone(), Some("no pg build serves 14")),
        refused
    );
    assert_eq!(unserved("pg", "14", refused.clone(), None), refused);
}
