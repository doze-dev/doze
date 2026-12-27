use super::*;

fn mac(root: &Path) -> Setup {
    Setup {
        os: Os::Mac,
        paths: Paths::under(root),
        home: PathBuf::from("/Users/me/.doze"),
        daemon: Daemon {
            program: PathBuf::from("/Applications/Doze.app/Contents/MacOS/doze"),
            args: vec![crate::HELPER_ARG.into()],
        },
        user: Some((501, 20)),
        by: By::Doze,
        leaves_older: false,
    }
}

/// The macOS job runs the copy with the helper argument, the person's registry and ids; the script stops the job (and
/// the one from before the daemon) before starting the new copy, so re-running setup restarts it, and routes the zone
/// with /etc/resolver/doze on the resolver's port.
#[test]
fn the_macos_script_boots_out_before_bootstrap() {
    let s = mac(Path::new("/r"));
    let plist = mac::launchd_plist(&s, 501, 20);
    let p = |path: &Path| path.display().to_string();
    let args = format!(
        "<string>{}</string>\n    <string>{}</string>\n    <string>{}</string>\n    <string>501</string>\n    \
         <string>20</string>",
        p(&s.paths.helper),
        crate::HELPER_ARG,
        p(&s.registry())
    );
    assert!(plist.contains(&args), "{plist}");
    let script = mac::plan_for(&s, &plist, &mac::fixd_plist(&s, 501)).script;
    let at = |needle: &str| {
        script
            .find(needle)
            .unwrap_or_else(|| panic!("no {needle:?} in\n{script}"))
    };
    let job = shell_quote(&p(&s.paths.launchd_job));
    assert!(
        at(&format!("launchctl bootout system {job}"))
            < at(&format!("launchctl bootstrap system {job}"))
    );
    assert!(
        at(&format!(
            "launchctl bootout system {}",
            shell_quote(&p(&s.paths.old_launchd_job))
        )) < at("cp ")
    );
    let port = crate::trust_store::mac_resolver_port();
    // The route is written whole beside /etc/resolver and renamed into it (configd never reads it empty), then
    // configd poked to read it, then mDNSResponder told to, then the caches flushed, in the same script (one prompt).
    let poke = crate::trust_store::MAC_POKE_CONFIGD;
    let reload = crate::trust_store::MAC_RELOAD_RESOLVERS;
    let flush = crate::trust_store::MAC_FLUSH_CACHE;
    let tmp = shell_quote(&p(&s
        .paths
        .resolver_dir
        .parent()
        .unwrap()
        .join(".doze-resolver-doze.tmp")));
    assert!(
        script.ends_with(&format!(
            "printf 'nameserver 127.0.0.1\\nport {port}\\n' > {tmp}\nmv -f {tmp} {}\n{poke}\n{reload}\n{flush}\n",
            shell_quote(&p(&s.paths.resolver_dir.join("doze")))
        )),
        "{script}"
    );
    assert_eq!(reload, "killall -HUP mDNSResponder 2>/dev/null || true");
    assert_eq!(flush, "dscacheutil -flushcache 2>/dev/null || true");
    assert_eq!(
        crate::setup::routes_written(&script),
        vec!["doze".to_string()]
    );
    let un = mac::uninstall_plan(&s, &["echo cleanup".into()]).script;
    assert!(
        un.contains(&format!(
            "rm -f {}\nrm -f {}/.doze-resolver-*.tmp\n{poke}\n{reload}\n{flush}\n",
            shell_quote(&p(&s.paths.resolver_dir.join("doze"))),
            shell_quote(&p(s.paths.resolver_dir.parent().unwrap()))
        )) && un.ends_with("echo cleanup\n"),
        "{un}"
    );
}

#[test]
fn the_helper_is_never_written_over_and_each_job_is_gone_before_it_is_loaded() {
    let s = mac(Path::new("/r"));
    let plist = mac::launchd_plist(&s, 501, 20);
    let script = mac::plan_for(&s, &plist, &mac::fixd_plist(&s, 501)).script;
    let at = |needle: &str| at_in(&script, needle);
    let p = |path: &Path| path.display().to_string();
    // Never written over while it runs: made beside it, then renamed.
    let copy = shell_quote(&format!("{}.new", p(&s.paths.helper)));
    let made = at(&format!(
        "cp '/Applications/Doze.app/Contents/MacOS/doze' {copy}"
    ));
    assert!(
        made < at(&format!(
            "mv -f {copy} {}",
            shell_quote(&p(&s.paths.helper))
        ))
    );
    // Each job is seen to be gone before it is loaded again.
    assert!(at("gone dev.doze.netd\n") < made && at("gone dev.doze.fixd\n") < made);
}

/// The daemon's job keeps it alive (a crash restarts it; a held block is waited out inside it, so it never exits
/// for that). The repair helper's job goes in after the daemon's, on the same copy, booted out first like it, with a
/// socket left from before removed first.
#[test]
fn the_daemon_is_kept_alive_and_the_helper_goes_in_beside_it() {
    let s = mac(Path::new("/r"));
    let plist = mac::launchd_plist(&s, 501, 20);
    assert!(
        plist.contains("<key>KeepAlive</key><true/>") && !plist.contains("SuccessfulExit"),
        "{plist}"
    );
    assert_eq!(crate::netd::VERSION_DARWIN, "9");
    let fixd = mac::fixd_plist(&s, 501);
    let script = mac::plan_for(&s, &plist, &fixd).script;
    let fixd_job = shell_quote(&s.paths.fixd_job.display().to_string());
    let install = format!(
        "printf '%s' {} > {fixd_job}\nrm -f '/var/run/doze-fixd.sock'\nlaunchctl bootstrap system {fixd_job}",
        shell_quote(&fixd)
    );
    assert!(
        at_in(&script, &format!("launchctl bootout system {fixd_job}")) < at_in(&script, &install),
        "{script}"
    );
    assert!(
        at_in(
            &script,
            &format!(
                "launchctl bootstrap system {}",
                shell_quote(&s.paths.launchd_job.display().to_string())
            )
        ) < at_in(&script, &install),
        "{script}"
    );
}

fn at_in(s: &str, needle: &str) -> usize {
    s.find(needle)
        .unwrap_or_else(|| panic!("no {needle:?} in\n{s}"))
}

/// The repair helper's job, whole: socket-activated on a socket only the person may connect to, the daemon's
/// root-owned copy run with the helper's argument and nothing a caller chooses, never started at load nor kept alive
/// (it exits when idle), its errors in its own log. And setup's check-then-plan sees a missing or different job as
/// work to do; the uninstall removes it.
#[test]
fn the_repair_helpers_job_is_socket_activated_for_the_person_only() {
    let s = mac(Path::new("/r"));
    let port = crate::trust_store::mac_resolver_port();
    // The helper's path as the code joins it (so the expectation holds where the separator is not '/').
    let helper = s.paths.helper.display().to_string();
    let want = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>dev.doze.fixd</string>
  <key>ThrottleInterval</key><integer>1</integer>
  <key>StandardErrorPath</key><string>/var/log/doze-fixd.log</string>
  <key>EnvironmentVariables</key>
  <dict><key>DOZE_FIXD_VERSION</key><string>2</string></dict>
  <key>Sockets</key>
  <dict>
    <key>Listener</key>
    <dict>
      <key>SockPathName</key><string>/var/run/doze-fixd.sock</string>
      <key>SockPathOwner</key><integer>501</integer>
      <key>SockPathGroup</key><integer>0</integer>
      <key>SockPathMode</key><integer>384</integer>
    </dict>
  </dict>
  <key>ProgramArguments</key>
  <array>
    <string>{helper}</string>
    <string>--doze-fixd</string>
    <string>501</string>
    <string>{port}</string>
  </array>
</dict>
</plist>
"#
    );
    let got = mac::fixd_plist(&s, 501);
    assert_eq!(got, want);
    assert_eq!(0o600, 384, "launchd's plist takes the mode in decimal");
    for absent in ["RunAtLoad", "KeepAlive", "UserName", "WatchPaths"] {
        assert!(!got.contains(absent), "{absent} in\n{got}");
    }
    assert_eq!(
        crate::fixd::Config::from_args(&[String::from("501"), port.clone()]).map(|c| c.uid),
        Some(501),
        "fixd reads back exactly the arguments the job gives it"
    );
    let un = mac::uninstall_plan(&s, &[]).script;
    let job = shell_quote(&s.paths.fixd_job.display().to_string());
    assert!(
        un.contains(&format!(
            "launchctl bootout system {job} 2>/dev/null || true"
        )),
        "{un}"
    );
    assert!(
        un.contains(&format!(
            "{job} {} {} '/var/run/doze-fixd.sock' '/var/run/doze-fixd.state' '/var/log/doze-fixd.log' \
             '/var/log/doze-fixd.log'.1\n",
            shell_quote(&s.paths.old_launchd_job.display().to_string()),
            shell_quote(&s.paths.helper.display().to_string())
        )),
        "the socket, the limits' state and both logs go too:\n{un}"
    );
}

/// Check needs no privilege and reports each part; a machine with nothing set up (every path in an empty folder) is
/// not OK on any system, and says why per step.
#[test]
fn check_on_a_bare_machine_says_what_is_missing() {
    let dir = std::env::temp_dir().join(format!("doze-names-bare-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for os in [Os::Mac, Os::Linux] {
        let mut s = mac(&dir);
        s.os = os;
        s.home = dir.join("home");
        let st = s.check();
        assert!(!st.ok(), "{os:?}: {st}");
        assert!(st.steps.iter().all(|step| !step.detail.is_empty()));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Go: TestCheckSeesADaemonFromAnOlderSetup. The daemon that runs is the copy setup made, so one from an older setup is
/// reported until setup runs again, and reading it changes nothing (the whole table is `standing_tests`').
#[test]
fn a_program_with_no_build_id_is_setups_work_and_this_build_is_not() {
    let dir = std::env::temp_dir().join(format!("doze-names-helper-build-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = mac(&dir);
    s.home = dir.join("home");
    assert_eq!(
        s.netd_state(),
        NetdState::Absent,
        "no job is not an old job"
    );
    std::fs::create_dir_all(s.paths.launchd_job.parent().unwrap()).unwrap();
    std::fs::create_dir_all(s.paths.helper.parent().unwrap()).unwrap();
    std::fs::write(&s.paths.launchd_job, mac::launchd_plist(&s, 501, 20)).unwrap();
    std::fs::write(&s.paths.helper, b"yesterday's doze, no build id").unwrap();
    for _ in 0..2 {
        assert_eq!(s.netd_state(), NetdState::Old(OLDER_BUILD));
        assert!(!s.netd_job_current(), "setup's work, not a repair's");
    }
    std::fs::copy(std::env::current_exe().unwrap(), &s.paths.helper).unwrap();
    assert!(s.netd_job_current(), "this build: current");
    std::fs::write(&s.paths.launchd_job, "<plist>no version</plist>").unwrap();
    assert_eq!(s.netd_state(), NetdState::Old(OLDER_NETD));
    let _ = std::fs::remove_dir_all(&dir);
}
