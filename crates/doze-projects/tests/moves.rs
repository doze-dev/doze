//! Several at once move one project's old state folder, on both ways: with the locks in it held through the rename, and, as on
//! Windows, with none open in it.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

#[path = "support/legacy.rs"]
mod support;

use doze_projects::StackKey;
use doze_projects::legacy::{self, Legacy};
use support::{legacy_folder, machine, parent_slug, project};

#[test]
fn of_several_at_once_one_moves_it_and_no_other_moves_it_again() {
    for (windows, round) in (0..40).map(|n| (n % 2 == 1, n)) {
        let m = machine();
        let dir = project(&m, "shop");
        let old = legacy_folder(&m, &parent_slug(&dir), &dir.join("doze.hcl"));
        let new = StackKey::for_config(&m.home, &dir);
        // Made by who took a lock in it: it goes aside.
        std::fs::create_dir_all(new.run_dir()).unwrap();
        let found: Vec<Option<Legacy>> = std::thread::scope(|s| {
            let all: Vec<_> = (0..4)
                .map(|_| {
                    s.spawn(|| {
                        doze_os::fs::keep_to_windows(windows);
                        legacy::adopt(&m.home, &dir)
                    })
                })
                .collect();
            all.into_iter().map(|t| t.join().unwrap()).collect()
        });
        let adopted = |f: &&Option<Legacy>| matches!(f, Some(Legacy::Adopted { .. }));
        assert_eq!(
            found.iter().filter(adopted).count(),
            1,
            "{round}: {found:?}"
        );
        assert_eq!(found.iter().flatten().count(), 1, "{round}: {found:?}");
        assert!(new.dir().join("data").exists() && !old.dir().exists());
        assert_eq!(legacy::set_aside(&m.home).len(), 1, "{round}");
    }
}

/// Whoever has it, another waits, and looks at everything after it.
#[test]
fn a_move_waits_for_another() {
    let m = machine();
    let dir = project(&m, "shop");
    let old = legacy_folder(&m, &parent_slug(&dir), &dir.join("doze.hcl"));
    let first = doze_projects::moves::alone(&m.home).unwrap();
    std::thread::scope(|s| {
        let second = s.spawn(|| legacy::adopt(&m.home, &dir));
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!second.is_finished() && old.dir().exists());
        drop(first);
        assert!(matches!(
            second.join().unwrap(),
            Some(Legacy::Adopted { .. })
        ));
    });
}
