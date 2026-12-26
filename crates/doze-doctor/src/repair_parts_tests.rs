//! Every stack's domains and the app's PATH link in the one repair: one part per stack with domains to set up, none for
//! a stack without, and the link only for an absolute program that is a file, on a system that has `/usr/local/bin`.

use super::*;
use crate::repair::{With, plan_with};
use doze_names::routes::Routes;
use doze_names::setup::{Daemon, Paths, Setup};

fn machine(root: &Path) -> Machine {
    doze_names::trust_store::fake::install(doze_names::trust_store::fake::Store::default());
    Machine {
        setup: Setup {
            os: Os::Mac,
            paths: Paths::under(root),
            home: root.join("home"),
            daemon: Daemon {
                program: "/opt/doze/bin/doze".into(),
                args: vec![doze_names::HELPER_ARG.into()],
            },
            user: Some((501, 20)),
            by: doze_names::setup::By::Doze,
            leaves_older: false,
        },
        zone_off: false,
        homes: Ok(Vec::new()),
    }
}

fn stack(m: &Machine, root: &Path, name: &str, domains: &[&str]) -> StackDomains {
    let project = root.join(name);
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("doze.hcl"), "").unwrap();
    let ds: Vec<String> = domains.iter().map(|d| (*d).to_owned()).collect();
    if !ds.is_empty() {
        Routes::open(m.home())
            .record(&crate::domains::key(&project), &ds)
            .unwrap();
    }
    StackDomains::recorded(m.home(), &project)
}

#[test]
fn every_stack_with_domains_is_a_part_of_the_one_repair() {
    let dir = tempfile::tempdir().unwrap();
    let m = machine(dir.path());
    let shop = stack(&m, dir.path(), "shop", &["dev.p1-shop.example"]);
    let market = stack(&m, dir.path(), "market", &["dev.p1-market.example"]);
    let bare = stack(&m, dir.path(), "bare", &[]);
    let r = plan_with(
        &m,
        &With {
            stacks: vec![&shop, &market, &bare],
            link: None,
        },
    );
    let domains: Vec<&Part> = r.parts.iter().filter(|p| p.kind == Kind::Domains).collect();
    assert_eq!(domains.len(), 2, "{:?}", r.parts);
    let one = r.one().unwrap();
    assert!(
        one.script.contains("dev.p1-shop.example") && one.script.contains("dev.p1-market.example")
    );
    // One prompt for all of it.
    assert!(r.parts.iter().any(|p| p.kind == Kind::Names));
    let items = crate::heal::report(&r, &m, &[&shop, &market], false);
    assert!(items.iter().any(|i| i.part == "the stacks' domains"));
    assert!(
        !items
            .iter()
            .any(|i| i.part.starts_with("doze on your PATH")),
        "no link was asked for"
    );
    doze_names::trust_store::fake::take();
}

#[test]
fn the_link_is_planned_only_for_a_program_that_can_be_linked() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("Doze.app/Contents/MacOS/doze");
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::write(&own, "app").unwrap();
    let part = link(Os::Mac, &own).unwrap();
    assert_eq!(part.kind, Kind::Link);
    assert!(
        part.plan
            .script
            .contains(&format!("ln -sf '{}' {PATH_LINK}", own.display()))
    );
    assert!(part.plan.as_user.is_empty() && part.plan.as_user_before.is_empty());
    assert!(link(Os::Windows, &own).is_none());
    assert!(link(Os::Mac, Path::new("relative/doze")).is_none());
    assert!(link(Os::Mac, &dir.path().join("missing")).is_none());
    let m = machine(dir.path());
    let r = plan_with(
        &m,
        &With {
            stacks: Vec::new(),
            link: Some(&own),
        },
    );
    assert!(r.parts.iter().any(|p| p.kind == Kind::Link));
    let items = crate::heal::report(&r, &m, &[], false);
    assert!(
        items
            .iter()
            .any(|i| i.part.starts_with("doze on your PATH"))
    );
    doze_names::trust_store::fake::take();
}

/// A path doctor shows never carries Windows' verbatim prefix; any other path is shown as it is.
#[test]
fn a_path_is_shown_without_its_verbatim_prefix() {
    assert_eq!(crate::shown_str(r"\\?\C:\Users\me\x"), r"C:\Users\me\x");
    assert_eq!(
        crate::shown_str(r"\\?\UNC\server\share\x"),
        r"\\server\share\x"
    );
    assert_eq!(crate::shown_str("/Users/me/.doze"), "/Users/me/.doze");
    assert_eq!(crate::shown(Path::new("/tmp/x")), "/tmp/x");
}
