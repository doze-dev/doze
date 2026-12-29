//! A doctor that hangs: it is ended after its time, and until it is gone no second one is begun beside it.
#![allow(clippy::unwrap_used)]
#![allow(clippy::disallowed_methods, reason = "a test draws for nobody")]

use std::time::{Duration, Instant};

use gpui::{AppContext as _, TestAppContext};

use super::{DOCTOR_WITHIN, Facts, Mode};

#[gpui::test]
fn a_doctor_that_hangs_has_no_second_beside_it_and_is_ended(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    crate::aside::for_real_here();
    let dir = tempfile::tempdir().unwrap();
    let calls = dir.path().join("calls");
    let doze = dir.path().join("doze");
    let script = format!(
        "#!/bin/sh\necho x >> '{}'\nexec sleep 60\n",
        calls.display()
    );
    doze_os::fs::write_script(&doze, &script).unwrap();
    let runs = || {
        std::fs::read_to_string(&calls)
            .unwrap_or_default()
            .lines()
            .count()
    };
    let facts = cx.new(|_| Facts::new(Mode::Live(Some(doze))));
    let look = |cx: &mut TestAppContext| {
        facts.update(cx, |f, cx| {
            f.forget_doctor(cx);
            f.doctor(&[], cx);
        });
        cx.run_until_parked();
    };
    let until = |cx: &mut TestAppContext, n: usize| {
        let began = Instant::now();
        while runs() < n {
            assert!(began.elapsed() < Duration::from_secs(20), "never run {n}");
            look(cx);
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    until(cx, 1);
    for _ in 0..10 {
        look(cx);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(runs(), 1, "one beside the one that hangs");
    cx.executor()
        .advance_clock(DOCTOR_WITHIN + Duration::from_secs(1));
    until(cx, 2);
    // The second is ended too: a test leaves nothing running.
    let on = facts.read_with(cx, |f, _| f.doctor_runs_on.clone());
    on.end();
    let began = Instant::now();
    while on.is_there() {
        assert!(began.elapsed() < Duration::from_secs(20), "it still runs");
        std::thread::sleep(Duration::from_millis(20));
    }
}
