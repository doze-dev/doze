#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

fn spots(root: &Path) -> Spots {
    let home = root.join("home");
    let docker = root.join("docker");
    std::fs::create_dir_all(home.join("ca")).unwrap();
    std::fs::create_dir_all(docker.join("contexts").join("meta")).unwrap();
    Spots {
        machine: vec![
            home.join("names.json"),
            home.join("routes.json"),
            home.join("ca"),
            root.join("resolver"),
        ],
        docker: vec![
            docker.join("config.json"),
            docker.join("contexts").join("meta"),
            root.join("run").join("docker.sock"),
        ],
        newest: vec![home.join("update.json")],
    }
}

/// Each kind of file says its own part, and a file nobody reads beside them says nothing.
#[test]
fn a_change_says_what_it_touches_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let s = spots(dir.path());
    let home = dir.path().join("home");
    let mut seen = Seen::read(&s);
    let mut step = |what: &dyn Fn()| {
        what();
        let now = Seen::read(&s);
        let p = seen.moved(&now);
        seen = now;
        p
    };
    assert_eq!(
        step(&|| std::fs::write(home.join("prefs.json"), "{}").unwrap()),
        Parts::NONE
    );
    assert_eq!(
        step(&|| std::fs::write(home.join("names.json"), "{}").unwrap()),
        Parts::MACHINE
    );
    assert_eq!(
        step(&|| std::fs::create_dir_all(dir.path().join("resolver")).unwrap()),
        Parts::MACHINE,
        "the resolver folder made"
    );
    assert_eq!(
        step(&|| std::fs::write(home.join("ca").join("root.crt"), "x").unwrap()),
        Parts::MACHINE
    );
    assert_eq!(
        step(&|| {
            std::fs::write(dir.path().join("docker").join("config.json"), "{}").unwrap();
        }),
        Parts::DOCKER
    );
    assert_eq!(
        step(&|| std::fs::write(home.join("update.json"), "{}").unwrap()),
        Parts::NEWEST
    );
    assert_eq!(step(&|| {}), Parts::NONE, "nothing moved");
}

#[cfg(unix)]
/// The hub hears a change from the watch itself: its wait ends only after an hour, so a change heard within seconds
/// was not found by a timer.
#[test]
fn the_hub_hears_a_change_without_a_timer() {
    use crate::hub::Options;
    use std::time::Instant;
    if !Watch::notifies() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let s = spots(dir.path());
    let home = dir.path().join("home");
    let o = Options {
        spots: Some(s),
        ..Options::new(&home)
    };
    let hub = Hub::new(o);
    // The thread reads how things look before it waits.
    std::thread::sleep(Duration::from_millis(300));
    let heard = |want: Parts, what: &dyn Fn()| {
        what();
        let t = Instant::now();
        let deadline = t + Duration::from_secs(5);
        loop {
            let Some(Ok(b)) = crate::select::block_on(hub.updates().recv(), Some(deadline)) else {
                panic!("{want:?} not heard in 5 s");
            };
            if b.hub.contains(want) {
                return t.elapsed();
            }
        }
    };
    let names = heard(Parts::MACHINE, &|| {
        std::fs::write(home.join("names.json.tmp"), "{}").unwrap();
        std::fs::rename(home.join("names.json.tmp"), home.join("names.json")).unwrap();
    });
    assert!(names < IDLE / 100, "{names:?}");
    let docker = heard(Parts::DOCKER, &|| {
        std::fs::create_dir_all(dir.path().join("run")).unwrap();
        std::os::unix::fs::symlink(
            "/elsewhere.sock",
            dir.path().join("run").join("docker.sock"),
        )
        .unwrap();
    });
    assert!(docker < Duration::from_secs(2), "{docker:?}");
}
