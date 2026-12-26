//! A port that nothing listens on, where a person looks: one sentence in status, why and url, and none once it listens.
#![allow(clippy::unwrap_used)]

use super::Report;
use crate::cmd::env::port_url;
use crate::cmd::why::Why;
use crate::paint::Paint;
use doze_control::{InstanceView, PortView, Snapshot};

fn queue(unopened: u16) -> InstanceView {
    InstanceView {
        name: "queue".into(),
        kind: "container".into(),
        state: "active".into(),
        declared: true,
        ports: vec![PortView {
            name: "web".into(),
            address: "queue.shop.doze:15672".into(),
            url: "http://queue.shop.doze:15672".into(),
            unopened,
            ..PortView::default()
        }],
        ..InstanceView::default()
    }
}

#[test]
fn a_port_that_nothing_listens_on_is_said_wherever_a_person_looks() {
    const SAID: &str = "queue is up, but nothing listens on its port 15672: take port \"web\" out of doze.hcl, or use an image that opens it";
    for unopened in [15672, 0] {
        let v = queue(unopened);
        let snap = Snapshot {
            instances: vec![v.clone()],
            ..Snapshot::default()
        };
        let table = Report::of(&snap, std::time::SystemTime::UNIX_EPOCH).human(Paint::new(false));
        let row = table.lines().find(|l| l.trim_start().starts_with("web"));
        assert_eq!(row.unwrap().contains(SAID), unopened != 0, "{table}");
        let why = Why::of("queue", Some((v.clone(), "pinned".into())), Vec::new());
        let why = why.human(Paint::new(false));
        assert_eq!(why.contains(SAID), unopened != 0, "{why}");
        // The address is what a script reads; the remark goes beside it.
        let (line, remark) = port_url(&v, "web").unwrap();
        assert_eq!(line.url, "http://queue.shop.doze:15672");
        assert_eq!(remark.as_deref(), (unopened != 0).then_some(SAID));
    }
}
