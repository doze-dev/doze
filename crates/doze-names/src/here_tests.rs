#![allow(clippy::unwrap_used)]
use super::*;

fn root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("doze-here-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The jobs are launchd's and systemd's, with paths as those systems write them: their tests are not Windows'.
#[cfg(unix)]
fn mac(home: &str) -> String {
    let file = crate::registry::FILE_NAME;
    format!("<array>\n<string>--netd</string>\n<string>{home}/{file}</string>\n</array>")
}

#[cfg(unix)]
fn linux(home: &str) -> String {
    let file = crate::registry::FILE_NAME;
    format!("[Service]\nExecStart=/usr/local/libexec/doze-netd --netd {home}/{file}\nRestart=no\n")
}

#[test]
fn each_part_missing_takes_away_what_it_gives() {
    assert_eq!(Here::of(false, false), Here::Off);
    assert_eq!(
        Here::of(false, true),
        Here::Off,
        "a front door nobody can resolve a name to"
    );
    assert_eq!(Here::of(true, false), Here::Ports);
    assert_eq!(Here::of(true, true), Here::Fronted);
    assert!(!Here::Off.named() && Here::Ports.named() && Here::Fronted.named());
    assert!(!Here::Ports.fronted() && Here::Fronted.fronted());
}

/// `DOZE_ZONE` first, and only without it the machine.
#[test]
fn the_switch_decides_before_the_machine() {
    for (value, switch) in [
        (Some("off"), Switch::Off),
        (Some(" No "), Switch::Off),
        (Some("0"), Switch::Off),
        (Some("FALSE"), Switch::Off),
        (Some("on"), Switch::On),
        (Some("1"), Switch::On),
        (Some("true"), Switch::On),
        (Some("Yes"), Switch::On),
        (Some(""), Switch::Unsaid),
        (Some("maybe"), Switch::Unsaid),
        (None, Switch::Unsaid),
    ] {
        assert_eq!(Switch::of(value), switch, "{value:?}");
    }
    for set_up in [true, false] {
        assert_eq!(Lead::decided(Switch::Off, || set_up), Lead::SwitchedOff);
        assert_eq!(Lead::decided(Switch::On, || set_up), Lead::Here);
    }
    assert_eq!(Lead::decided(Switch::Unsaid, || true), Lead::Here);
    assert_eq!(Lead::decided(Switch::Unsaid, || false), Lead::NotSetUp);
}

#[test]
fn a_tests_home_is_never_led_to() {
    let home = Path::new("/nonexistent");
    assert_eq!(Lead::of(home, Switch::Unsaid), Lead::NotSetUp);
    if Switch::here() == Switch::Unsaid {
        assert_eq!(Here::at(home), Here::Off);
    }
}

#[cfg(unix)]
#[test]
fn a_job_for_another_homes_registry_does_not_lead_here() {
    let home = Path::new("/Users/me/.doze");
    for text in [mac("/Users/me/.doze"), linux("/Users/me/.doze")] {
        assert_eq!(another_in(&text, home), None, "{text}");
    }
    for (text, theirs) in [
        (mac("/Users/you/.doze"), "/Users/you/.doze"),
        (linux("/tmp/other"), "/tmp/other"),
    ] {
        assert_eq!(another_in(&text, home), Some(theirs.into()), "{text}");
    }
    assert_eq!(another_in("nothing about a registry", home), None);
    // A folder with an ampersand or a space in its name, as launchd's file writes it, and as a unit's does.
    let odd = Path::new("/Users/a & b/.doze");
    for text in [mac("/Users/a &amp; b/.doze"), linux("/Users/a & b/.doze")] {
        assert_eq!(another_in(&text, odd), None, "{text}");
        assert_eq!(another_in(&text, home), Some(odd.into()), "{text}");
    }
}

/// The same folder by another spelling is one home: names there are not another's.
#[cfg(unix)]
#[test]
fn a_home_by_another_spelling_is_the_same_home() {
    let dir = root("spelling");
    let (real, link) = (dir.join("real"), dir.join("link"));
    std::fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let job = dir.join("job");
    std::fs::write(&job, mac(&real.to_string_lossy())).unwrap();
    assert_eq!(serves_another(&job, &link), None);
    assert_eq!(serves_another(&job, &dir), Some(real));
    assert_eq!(serves_another(&dir.join("no job"), &link), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_route_is_this_zones_or_it_is_not_one() {
    let dir = root("route");
    assert!(!routed(&dir), "no file");
    let file = dir.join(crate::SUFFIX);
    std::fs::write(&file, "nameserver 10.0.0.1\nport 53\n").unwrap();
    assert!(!routed(&dir), "somebody else's");
    std::fs::write(
        &file,
        format!("nameserver 127.0.0.1\nport {}\n", resolver_port()),
    )
    .unwrap();
    assert!(routed(&dir));
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a stack is told and what a list shows come from one look at the machine: every state of it, on a Mac's files.
#[cfg(target_os = "macos")]
#[test]
fn a_stack_and_a_list_are_told_the_same() {
    let dir = root("same");
    let at = |p: &str| dir.join(p.trim_start_matches('/'));
    let home = dir.join("home");
    let (route, job) = (at(crate::MAC_RESOLVER_DIR), at(crate::MAC_NETD_JOB));
    for d in [&home, &route, &job.parent().unwrap().to_path_buf()] {
        std::fs::create_dir_all(d).unwrap();
    }
    let ours = format!("nameserver 127.0.0.1\nport {}\n", resolver_port());
    let jobs = [
        None,
        Some(mac(&home.to_string_lossy())),
        Some(mac("/Users/you/.doze")),
    ];
    for routed in [false, true] {
        for (whose, text) in jobs.iter().enumerate() {
            let _ = std::fs::remove_file(route.join(crate::SUFFIX));
            let _ = std::fs::remove_file(&job);
            if routed {
                std::fs::write(route.join(crate::SUFFIX), &ours).unwrap();
            }
            if let Some(text) = text {
                std::fs::write(&job, text).unwrap();
            }
            let led = routed && whose != 2;
            assert_eq!(set_up(&home, &at, NOW), led, "{routed} {whose}");
            for switch in [Switch::Unsaid, Switch::Off, Switch::On] {
                let lead = Lead::decided(switch, || set_up(&home, &at, NOW));
                let named = match switch {
                    Switch::Off => false,
                    Switch::On => true,
                    Switch::Unsaid => led,
                };
                assert_eq!(lead == Lead::Here, named, "{switch:?} {routed} {whose}");
                // A list needs the network daemon to run too, and never has a name where a stack has none.
                for runs in [true, false] {
                    crate::listen::pretend_served(Some(runs));
                    assert_eq!(Here::served(&home, lead).named(), named && runs);
                }
            }
        }
    }
    crate::listen::pretend_served(None);
    let _ = std::fs::remove_dir_all(&dir);
}
