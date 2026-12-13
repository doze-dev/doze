use super::*;
use crate::library::{Check, Doctor};

fn check(section: &'static str, name: &str, ok: bool, fix: &str) -> Check {
    Check {
        name: name.into(),
        ok,
        text: format!("{name} text"),
        section,
        fix: fix.into(),
        ..Check::default()
    }
}

/// Settings and Needs you show doctor's verdict and doctor's fix as doctor said them: nothing is judged or worded here.
#[test]
fn every_part_is_doctors_with_doctors_fix() {
    let link = "sudo ln -sf /x/Doze.app/Contents/MacOS/doze /usr/local/bin/doze";
    let mut path = check("app", "doze on PATH", true, link);
    path.attention = true;
    let d = Doctor {
        checks: vec![
            check("names", "https", false, "doze doctor --fix"),
            check("names", "network", false, "doze dns-setup"),
            check("names", "resolver route", true, ""),
            check("domains", "route shop.test", false, "doze trust"),
            path,
        ],
    };
    let p = parts(&d);
    let fixes: Vec<&str> = p.iter().map(|p| p.fix.as_str()).collect();
    assert_eq!(
        fixes,
        [
            "doze doctor --fix",
            "doze dns-setup",
            "",
            "doze trust",
            link,
            ""
        ]
    );
    assert_eq!(p[5].name, SHELL_PART);
    let a = attention_parts(&d);
    let a: Vec<(&str, &str, bool)> = a
        .iter()
        .map(|p| (p.section.as_str(), p.fix.as_str(), p.attention))
        .collect();
    assert_eq!(
        a,
        [
            ("names", "doze doctor --fix", false),
            ("names", "doze dns-setup", false),
            ("names", "", false),
            ("domains", "doze trust", false),
            ("app", link, true),
        ]
    );
    assert_eq!(to_do(&p), 3);
    assert_eq!(side_word(&p, 0), "3 to do");
    assert!(fixable(&p));
    assert_eq!(
        banner(&p, true).0,
        "3 parts are not in place. Each row below says what puts it there."
    );
    let r = report(&p);
    assert!(
        r.starts_with("✗ names · https · https text   fix: doze doctor --fix\n✗ names · network")
    );
    assert_eq!(
        sections(&p).iter().map(|s| s.1).collect::<Vec<_>>(),
        [".doze names", "domains", "the app"]
    );
}

#[test]
fn all_good() {
    let d = Doctor {
        checks: vec![check("app", "doze on PATH", true, "")],
    };
    let p = parts(&d);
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
