//! The routes' half of the trust tests (`trust_tests.rs` has the authority's): each system's route lines, and the
//! macOS route's state table.

use super::*;

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "doze-names-trust-routes-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Linux restates the whole list (the zone and every kept route) now and in the zone unit's drop-in; Windows writes
/// and removes a rule per route, both namespaces of the domain, and only its own; the authority goes into the
/// distribution's bundle or the machine's Root store.
#[test]
fn linux_restates_the_list_and_windows_writes_a_rule_per_route() {
    let keep = strings(&["dev.acme.com", "api.acme.com"]);
    let s = scripts::routes(Os::Linux, &keep, &strings(&["api.acme.com"]), &[], &|_| {
        false
    });
    assert!(
        s.contains("resolvectl domain doze0 ~doze ~dev.acme.com ~api.acme.com 2>/dev/null || true"),
        "{s}"
    );
    assert!(
        s.contains("ExecStart=-/usr/bin/resolvectl domain doze0 ~doze ~dev.acme.com ~api.acme.com"),
        "{s}"
    );
    assert!(scripts::restates_routes(Os::Linux) && !scripts::restates_routes(Os::Windows));

    let w = scripts::routes(
        Os::Windows,
        &keep,
        &strings(&["api.acme.com"]),
        &strings(&["old.acme.com"]),
        &|_| false,
    );
    assert!(
        w.contains("Add-DnsClientNrptRule -Namespace 'api.acme.com','.api.acme.com'"),
        "{w}"
    );
    assert!(w.contains("-Comment 'doze route'"), "{w}");
    assert!(w.contains("$_.Namespace -contains '.old.acme.com'"), "{w}");
    assert!(!w.contains("dev.acme.com"), "only what was asked: {w}");
    assert!(
        !s.contains("mDNSResponder") && !w.contains("mDNSResponder"),
        "the reload is macOS's alone"
    );

    let dir = scratch("stores").join("ca");
    let ca = Ca::load_or_create(&dir).unwrap();
    let lt = scripts::trust(Os::Linux, &ca, false);
    assert!(lt.root.contains("cp -f '") && lt.user.is_empty(), "{lt:?}");
    let wt = scripts::trust(Os::Windows, &ca, false);
    assert!(wt.user.is_empty(), "{wt:?}");
    let wt = wt.root;
    assert!(
        wt.starts_with("certutil.exe -addstore -f Root '") && wt.contains("exit $LASTEXITCODE"),
        "{wt}"
    );
    assert!(
        scripts::untrust(Os::Windows, Some(&ca))
            .root
            .contains(&format!("-eq '{}'", ca.fingerprint()))
    );
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

/// The route's state table (macOS, with /etc/resolver swapped for a folder of the test's own): no file is written
/// (once, through a temporary file and a rename); doze's own file in place is left alone, and a re-run after the
/// write plans nothing at all; someone else's file is never touched, and is said to be someone else's.
#[cfg(target_os = "macos")]
#[test]
fn a_route_in_place_is_left_alone_and_a_rerun_does_nothing() {
    let dir = scratch("route-table").join("resolver");
    std::fs::create_dir_all(&dir).unwrap();
    crate::trust_store::pretend_resolver_dir(Some(dir.clone()));
    let d = "dev.table.example";
    let ours = format!(
        "nameserver 127.0.0.1\nport {}\n",
        crate::trust_store::mac_resolver_port()
    );
    let rows: [(Option<&str>, bool, bool); 3] = [
        (None, true, false),
        (Some(ours.as_str()), false, false),
        (Some("nameserver 10.0.0.1\n"), false, true),
    ];
    for (file, writes, foreign) in rows {
        let _ = std::fs::remove_file(dir.join(d));
        if let Some(text) = file {
            std::fs::write(dir.join(d), text).unwrap();
        }
        let req = TrustRequest {
            domains: strings(&[d]),
            ..Default::default()
        };
        let (plan, others) = trust_plan(Os::Mac, &req);
        assert_eq!(plan.is_some(), writes, "{file:?}: {plan:?}");
        assert_eq!(others == strings(&[d]), foreign, "{file:?}: {others:?}");
        let Some(plan) = plan else { continue };
        assert_eq!(scripts::routes_written(&plan.script), strings(&[d]));
        // The write is followed by the poke, the HUP and the flush, in that order (configd, then mDNSResponder).
        let tail: Vec<&str> = plan.script.lines().rev().take(3).collect();
        assert_eq!(
            tail,
            [
                crate::trust_store::MAC_FLUSH_CACHE,
                crate::trust_store::MAC_RELOAD_RESOLVERS,
                crate::trust_store::MAC_POKE_CONFIGD
            ],
            "{}",
            plan.script
        );
        assert!(
            plan.script.contains(&format!(
                "mv -f '/etc/.doze-resolver-{d}.tmp' '/etc/resolver/{d}'"
            )),
            "{}",
            plan.script
        );
        // Root's part as macOS runs it: the rename leaves doze's file in place.
        std::fs::write(dir.join(d), &ours).unwrap();
        let (again, others) = trust_plan(Os::Mac, &req);
        assert!(
            again.is_none() && others.is_empty(),
            "a re-run does nothing: {again:?}"
        );
        assert!(trust_status(&req).iter().all(|s| s.done));
    }
    crate::trust_store::pretend_resolver_dir(None);
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

/// The routes a script wrote are read back from its renames, whatever the domain's labels: one with a `tmp` label
/// is not cut short at it. Removal sweeps doze's stale temporary files by their exact prefix; a write does not.
#[test]
fn routes_written_reads_each_rename_and_removal_sweeps_stale_temporary_files() {
    let s = scripts::routes(
        Os::Mac,
        &[],
        &strings(&["api.tmp.dev", "tmp.example", "x.y"]),
        &[],
        &|_| false,
    );
    assert_eq!(
        scripts::routes_written(&s),
        strings(&["api.tmp.dev", "tmp.example", "x.y"]),
        "{s}"
    );
    assert!(!s.contains(scripts::MAC_STALE_TMP), "{s}");
    assert_eq!(
        scripts::routes_written("mv -f '/etc/.doze-resolver-a.tmp.tmp' '/etc/resolver/a.tmp'"),
        strings(&["a.tmp"])
    );
    for not_ours in [
        "mv -f '/etc/resolver/x' '/etc/resolver/y'",
        "mv -f /etc/.doze-resolver-x.tmp /etc/resolver/x",
        "rm -f '/etc/.doze-resolver-x.tmp'",
        "mv -f '/etc/.doze-resolver-.tmp' '/etc/resolver/'",
    ] {
        assert!(scripts::routes_written(not_ours).is_empty(), "{not_ours}");
    }
    let r = scripts::routes(Os::Mac, &[], &[], &strings(&["old.example"]), &|_| false);
    assert_eq!(scripts::MAC_STALE_TMP, "rm -f /etc/.doze-resolver-*.tmp");
    let lines: Vec<&str> = r.lines().collect();
    assert_eq!(
        lines,
        [
            "rm -f '/etc/resolver/old.example'",
            scripts::MAC_STALE_TMP,
            crate::trust_store::MAC_POKE_CONFIGD,
            crate::trust_store::MAC_RELOAD_RESOLVERS,
            crate::trust_store::MAC_FLUSH_CACHE
        ]
    );
}
