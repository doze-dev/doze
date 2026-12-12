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
    }
}

/// Go: TestCheckSeesADaemonFromAnOlderSetup. The daemon that runs is the copy setup made, so a job from an older setup
/// is reported until setup runs again; no job, or this build's, is not; nor is a job from before the version was
/// recorded at all.
#[test]
fn check_sees_a_daemon_from_an_older_setup() {
    let dir = std::env::temp_dir().join(format!("doze-names-job-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("job.plist");
    assert!(!mac::netd_outdated(&path), "no job is not an old job");
    let current = mac::launchd_plist(&mac(Path::new("/")), 501, 20);
    std::fs::write(&path, &current).unwrap();
    assert!(!mac::netd_outdated(&path), "this build's job is current");
    let older = current.replace(
        &format!("<string>{}</string></dict>", crate::netd::VERSION_DARWIN),
        "<string>3</string></dict>",
    );
    assert_ne!(older, current);
    std::fs::write(&path, older).unwrap();
    assert!(
        mac::netd_outdated(&path),
        "a job naming an earlier version is old"
    );
    let (from, to) = (
        current.find("  <key>EnvironmentVariables</key>").unwrap(),
        current.find("  <key>ProgramArguments</key>").unwrap(),
    );
    std::fs::write(&path, format!("{}{}", &current[..from], &current[to..])).unwrap();
    assert!(mac::netd_outdated(&path), "a job with no version is old");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Each daemon version a Mac can have installed, and what the check makes of it, read twice (the check changes
/// nothing, so a second read agrees): 7 is the last daemon without UDP (reachability note, step 6), so a machine
/// with it is offered setup again, which one password applies; 8 is this build's.
#[test]
fn the_daemon_before_udp_is_offered_the_update_and_the_check_is_idempotent() {
    let dir = std::env::temp_dir().join(format!("doze-names-job-udp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("job.plist");
    let current = mac::launchd_plist(&mac(Path::new("/")), 501, 20);
    let at = |v: &str| {
        current.replace(
            &format!("<string>{}</string></dict>", crate::netd::VERSION_DARWIN),
            &format!("<string>{v}</string></dict>"),
        )
    };
    for (installed, outdated) in [
        ("5", true),
        ("6", true),
        ("7", true),
        ("8", false),
        ("9", true),
    ] {
        std::fs::write(&path, at(installed)).unwrap();
        let first = mac::netd_outdated(&path);
        assert_eq!(first, outdated, "netd {installed}");
        assert_eq!(
            mac::netd_outdated(&path),
            first,
            "netd {installed}, read again"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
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
        )) < at("cp -f ")
    );
    assert!(
        at(&format!(
            "cp -f '/Applications/Doze.app/Contents/MacOS/doze' {}",
            shell_quote(&p(&s.paths.helper))
        )) > 0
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
    assert_eq!(crate::netd::VERSION_DARWIN, "8");
    let fixd = mac::fixd_plist(&s, 501);
    let script = mac::plan_for(&s, &plist, &fixd).script;
    let fixd_job = shell_quote(&s.paths.fixd_job.display().to_string());
    let install = format!(
        "cat > {fixd_job} <<'PLIST'\n{fixd}PLIST\nrm -f '/var/run/doze-fixd.sock'\nlaunchctl bootstrap system {fixd_job}"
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
  <dict><key>DOZE_FIXD_VERSION</key><string>1</string></dict>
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

/// Setup's install decision, as a state table: the jobs (both plists) word for word this build's or not, the
/// installed program this build of the helper code or not, the daemon serving (its checks pass) or not. Only all
/// three gives "nothing to do"; and the network check names an older job first, then an older build of the program.
#[test]
fn an_older_helper_program_is_installed_again_even_when_the_jobs_are_the_same() {
    let mut rows = 0;
    for checks_ok in [true, false] {
        for jobs_same in [true, false] {
            for helper_same in [true, false] {
                let want = !(checks_ok && jobs_same && helper_same);
                assert_eq!(
                    mac::install_needed(checks_ok, jobs_same, helper_same),
                    want,
                    "checks {checks_ok}, jobs {jobs_same}, helper {helper_same}"
                );
                rows += 1;
            }
        }
    }
    assert_eq!(rows, 8);
    assert_eq!(mac::older(false, false), None);
    assert_eq!(mac::older(true, false), Some(super::OLDER_NETD));
    assert_eq!(mac::older(false, true), Some(super::OLDER_BUILD));
    assert_eq!(
        mac::older(true, true),
        Some(super::OLDER_NETD),
        "the job first: setup again fixes both"
    );
    assert!(
        super::OLDER_BUILD
            .starts_with("the network daemon is an older build: doze dns-setup updates it")
    );
    // The program is read for its build id: one with none (an older doze), or another id, is another build; the
    // current program is not; and the job being current is not enough for a repair to be tried on it.
    let dir = std::env::temp_dir().join(format!("doze-names-helper-build-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = mac(&dir);
    s.home = dir.join("home");
    std::fs::create_dir_all(s.paths.launchd_job.parent().unwrap()).unwrap();
    std::fs::create_dir_all(s.paths.helper.parent().unwrap()).unwrap();
    std::fs::write(&s.paths.launchd_job, mac::launchd_plist(&s, 501, 20)).unwrap();
    std::fs::write(&s.paths.helper, b"yesterday's doze, no build id").unwrap();
    assert!(
        !s.netd_job_current(),
        "an older program: setup's work, not a repair's"
    );
    std::fs::copy(std::env::current_exe().unwrap(), &s.paths.helper).unwrap();
    assert!(s.netd_job_current(), "this build: current");
    let _ = std::fs::remove_dir_all(&dir);
}
