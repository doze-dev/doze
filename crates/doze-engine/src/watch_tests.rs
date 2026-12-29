//! What a look finds, and how often one is made where the system does not tell.
#![allow(clippy::unwrap_used)]

use super::*;

/// After a minute of nothing the looks are three intervals apart; a change still waits for one quiet interval, so it is
/// reported within four of them, and the looks are one interval apart again after it.
#[test]
fn quiet_files_are_looked_at_less_often_until_they_change() {
    let i = INTERVAL;
    assert_eq!(next_gap(i * 59, false), i);
    assert_eq!(next_gap(i * 60, false), i * 3);
    assert_eq!(
        next_gap(i * 600, true),
        i,
        "a change settling is looked at each interval"
    );
    assert_eq!(next_gap(Duration::ZERO, false), i);
}

#[test]
fn a_file_that_changed_came_or_went_is_a_difference_and_the_first_by_name_is_said() {
    let snap = |files: &[(&str, u64)]| -> Snapshot {
        let one = |(p, n): &(&str, u64)| (PathBuf::from(p), (*n, None));
        files.iter().map(one).collect()
    };
    let was = snap(&[("b", 1), ("c", 1)]);
    assert_eq!(changed(&was, &was), None);
    for (now, first) in [
        (vec![("b", 1), ("c", 2)], "c"),
        (vec![("a", 1), ("b", 2), ("c", 1)], "a"),
        (vec![("c", 2)], "b"),
    ] {
        assert_eq!(changed(&was, &snap(&now)).unwrap(), PathBuf::from(first));
    }
}
