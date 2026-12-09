//! The first `dzc` on a Mac, against the same stand-in for launchd as `install`.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;

/// Storyboard cli-01 (audit 2026-12-09: the formula asked for `dzc install` first): the first `dzc` of a program
/// that carries a set installs the per-user job itself and says so once; `doze containers` (Doze.app installs
/// the engine) and a program with no set beside it set nothing up.
#[test]
fn the_first_dzc_sets_the_engine_up_and_says_so_once() {
    let mac = Mac::new("firstrun");
    let set = mac.set("0.3.0", "aaaaaaaaaaaaaaaa");
    let said = |inv: &Invocation| mac.typed(inv, &["status"]).2.contains("set up for you");
    assert!(
        !said(&Invocation::dzc()) && mac.plist().is_none(),
        "no set beside it"
    );
    *mac.stand.assets.borrow_mut() = Some(set.display().to_string());
    assert!(
        !said(&Invocation::doze()) && mac.plist().is_none(),
        "Doze.app's to install"
    );
    let (_, _, err) = mac.dzc(&[]);
    let line =
        "  ✓  set up for you · the engine starts when something connects and leaves when idle\n\n";
    assert!(err.starts_with(line), "{err}");
    assert_eq!(mac.running().as_deref(), Some("0.3.0-aaaaaaaaaaaa"));
    assert_eq!(mac.calls().len(), 1, "one bootstrap");
    assert!(!said(&Invocation::dzc()), "once");
    assert_eq!(mac.calls(), Vec::<String>::new());
}
