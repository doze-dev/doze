#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use doze_doctor::State;

#[test]
fn the_services_line_names_what_is_not_well_and_never_fails() {
    use doze_control::{CheckView, InstanceView};
    let inst = |name: &str, checks: Vec<(&str, &str)>| InstanceView {
        name: name.into(),
        checks: checks
            .into_iter()
            .map(|(title, status)| CheckView {
                name: title.into(),
                status: status.into(),
                ..CheckView::default()
            })
            .collect(),
        ..InstanceView::default()
    };
    let ok = super::services(&[inst("db", vec![])]);
    assert_eq!(
        (ok.state, ok.detail.as_str()),
        (State::Ok, "nothing reported wrong")
    );
    let warn = super::services(&[inst("cloud", vec![("data passed 20 GB", "warn")])]);
    assert_eq!(
        (warn.state, warn.detail.as_str()),
        (State::Warn, "1 warning reported; nothing failing")
    );
    let bad = super::services(&[
        inst(
            "events",
            vec![("2 partitions are offline", "bad"), ("slow disk", "warn")],
        ),
        inst("cloud", vec![("data passed 20 GB", "warn")]),
    ]);
    assert_eq!(
        (bad.state, bad.detail.as_str()),
        (State::Warn, "not well: events")
    );
    assert_eq!(
        bad.more,
        [
            "events: 2 partitions are offline (bad)",
            "events: slow disk (warn)",
            "cloud: data passed 20 GB (warn)"
        ]
    );
}
