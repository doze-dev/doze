use super::*;
use crate::library::{Check, Doctor};

#[test]
fn needs_you_gets_the_app_part_with_its_link_command() {
    let d = Doctor {
        checks: vec![
            check("names", "network", false),
            check("domains", "route a.example", false),
        ],
    };
    let at = DozeAt {
        on_path: None,
        own: Some(PathBuf::from("/Applications/Doze.app/Contents/MacOS/doze")),
    };
    let p = attention_parts(&d, &at, "v0.2.0");
    let fixes: Vec<(&str, &str)> = p
        .iter()
        .map(|p| (p.section.as_str(), p.fix.as_str()))
        .collect();
    assert_eq!(
        fixes,
        [
            ("names", "doze dns-setup"),
            ("domains", "doze trust"),
            (
                "app",
                "ln -sf /Applications/Doze.app/Contents/MacOS/doze /usr/local/bin/doze"
            ),
        ]
    );
    assert_eq!(
        p[2].text,
        "not on your PATH: a terminal and scripts cannot find doze"
    );
    let found = DozeAt {
        on_path: Some(PathBuf::from(PATH_LINK)),
        own: None,
    };
    let app = attention_parts(&Doctor::default(), &found, "v0.2.0");
    assert!(app[0].ok && app[0].fix.is_empty());
}

/// A terminal's `doze` that is not the app's (an older one, the Go doze) is not in place: the app's is linked over
/// it, and nothing found on the `PATH` counts as the app's.
#[test]
fn another_doze_on_the_path_is_not_the_apps() {
    let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let (bin, app) = (dir.path().join("bin"), dir.path().join("app"));
    for d in [&bin, &app] {
        std::fs::create_dir_all(d).unwrap_or_else(|e| panic!("{e}"));
    }
    std::fs::write(bin.join("doze"), "old").unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(app.join("doze-app"), "new").unwrap_or_else(|e| panic!("{e}"));
    let own = app.join("doze-app");
    let at = DozeAt::find(Some(bin.as_os_str()), Some(&own));
    assert_eq!(at.on_path, Some(bin.join("doze")));
    assert_eq!(at.own.as_deref(), Some(own.as_path()));
    let p = app_part(&at, "v0.3.0");
    assert!(!p.ok);
    assert!(p.text.contains("another, older doze"), "{}", p.text);
    assert_eq!(p.fix, format!("ln -sf {} {PATH_LINK}", own.display()));
    #[cfg(unix)]
    {
        std::fs::remove_file(bin.join("doze")).unwrap_or_else(|e| panic!("{e}"));
        std::os::unix::fs::symlink(&own, bin.join("doze")).unwrap_or_else(|e| panic!("{e}"));
        let at = DozeAt::find(Some(bin.as_os_str()), Some(&own));
        assert_eq!(at.own, None, "the app's own link is in place");
        assert!(app_part(&at, "v0.3.0").ok);
    }
    let none = app_part(&DozeAt::default(), "v0.3.0");
    assert!(
        !none.ok && none.fix.is_empty(),
        "nothing to install from elsewhere"
    );
}

fn check(section: &'static str, name: &str, ok: bool) -> Check {
    Check {
        name: name.into(),
        ok,
        text: format!("{name} text"),
        section,
        ..Check::default()
    }
}

#[test]
fn the_https_row_names_the_same_command_as_doctor() {
    let d = Doctor {
        checks: vec![
            check("names", "https", false),
            check("names", "network", false),
        ],
    };
    let at = DozeAt {
        on_path: Some(PathBuf::from(PATH_LINK)),
        own: None,
    };
    let p = parts(&d, &at, "v0.2.0");
    assert_eq!(
        (p[0].fix.as_str(), p[1].fix.as_str()),
        ("doze doctor --fix", "doze dns-setup")
    );
    let a = attention_parts(&d, &at, "v0.2.0");
    assert_eq!(a[0].fix, "doze doctor --fix");
}

#[test]
fn each_failing_part_has_its_fix_and_the_report_says_it() {
    let d = Doctor {
        checks: vec![
            check("names", "network", false),
            check("names", "resolver route", true),
            check("domains", "route shop.test", false),
        ],
    };
    let at = DozeAt {
        on_path: None,
        own: Some("/x/Doze.app/Contents/MacOS/doze".into()),
    };
    let p = parts(&d, &at, "v0.2.0");
    assert_eq!(p.len(), 5);
    assert_eq!(p[4].name, SHELL_PART);
    assert_eq!(p[0].fix, "doze dns-setup");
    assert_eq!(p[1].fix, "");
    assert_eq!(p[2].fix, "doze trust");
    assert_eq!(
        p[3].fix,
        "ln -sf /x/Doze.app/Contents/MacOS/doze /usr/local/bin/doze"
    );
    assert_eq!(to_do(&p), 3);
    assert_eq!(side_word(&p, 0), "3 to do");
    assert!(fixable(&p));
    assert_eq!(
        banner(&p, true).0,
        "3 parts are not in place. Each row below says what puts it there."
    );
    let r = report(&p);
    assert!(r.starts_with(
        "✗ names · network · network text   fix: doze dns-setup\n✓ names · resolver route"
    ));
    assert_eq!(
        sections(&p).iter().map(|s| s.1).collect::<Vec<_>>(),
        [".doze names", "domains", "the app"]
    );
}

#[test]
fn all_good() {
    let at = DozeAt {
        on_path: Some(PATH_LINK.into()),
        own: None,
    };
    let p = parts(&Doctor::default(), &at, "v0.2.0");
    assert_eq!(
        p[0].text,
        "/usr/local/bin/doze, the app's own doze (v0.2.0)"
    );
    assert_eq!(side_word(&p, 0), "all good");
    assert_eq!(side_word(&p, 3), "3 left behind");
    assert_eq!(banner(&p, false).0, "Everything is in place.");
    let (line, _, warn) = banner_with(&p, false, 2, 1);
    assert_eq!(
        line,
        "Every part is in place, but stacks left 2 things behind."
    );
    assert!(warn);
    assert_eq!(banner_with(&p, false, 0, 0).0, "Everything is in place.");
}

#[test]
fn the_shell_path_row_says_where_the_path_came_from_and_never_asks_for_a_fix() {
    use doze_os::shell_env::{Found, Why};
    use std::collections::BTreeMap;
    let coming = shell_part(None);
    assert!(coming.ok && !coming.attention && coming.text.contains("asking"));
    let term = shell_part(Some(&Found::Inherited));
    assert!(term.ok && !term.attention && term.text.contains("terminal"));
    let vars = BTreeMap::from([("PATH".to_owned(), "/a:/b".to_owned())]);
    let shell = shell_part(Some(&Found::Shell {
        shell: "/bin/zsh".into(),
        vars: vars.clone(),
    }));
    assert!(shell.ok && !shell.attention, "{shell:?}");
    assert_eq!(
        shell.text,
        "from your login shell (/bin/zsh): 2 folders on PATH"
    );
    assert_eq!(shell.more, ["PATH=/a:/b"]);
    let slow = shell_part(Some(&Found::Fallback {
        shell: "/bin/zsh".into(),
        why: Why::Slow(std::time::Duration::from_secs(3)),
        vars,
    }));
    assert!(slow.ok && slow.attention && slow.fix.is_empty());
    assert!(
        slow.text.contains("did not answer within 3 s"),
        "{}",
        slow.text
    );
    // Amber, with nothing for Fix everything to run.
    assert_eq!(to_fix(&[slow]), 0);
}
