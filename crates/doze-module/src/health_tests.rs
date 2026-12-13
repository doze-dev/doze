#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use doze_module_proto::frame::Decoder;

async fn next_report(r: &mut doze_os::channel::Reader, d: &mut Decoder) -> Report {
    let mut buf = [0u8; 4096];
    loop {
        if let Some(f) = d.next_frame().unwrap() {
            assert_eq!(f.kind, Kind::Event);
            return doze_module_proto::msg::decode(&f.body).unwrap();
        }
        let n = r.read(&mut buf).await.unwrap();
        assert!(n > 0, "the reporter closed the channel");
        d.push(&buf[..n]);
    }
}

#[tokio::test]
async fn changes_close_together_are_one_report_of_the_whole_set() {
    let (host, ours) = doze_os::channel::pair().await.unwrap();
    let (mut r, _w) = host.split();
    let (_r, w) = ours.split();
    let health = Reporter::over(&tokio::runtime::Handle::current(), w);
    assert!(health.connected());
    let mut d = Decoder::new(doze_os::channel::TRAILER_LEN);
    let offline = Condition::bad("partition_offline", "2 partitions are offline").fix(Fix::Restart);
    health.raise(offline.clone());
    health.raise(Condition::warn("data_large", "data passed 20 GB"));
    health.raise(offline.clone());
    assert_eq!(
        next_report(&mut r, &mut d).await.conditions,
        vec![
            offline.clone(),
            Condition::warn("data_large", "data passed 20 GB")
        ]
    );
    health.clear("data_large");
    health.clear("never_raised");
    assert_eq!(next_report(&mut r, &mut d).await.conditions, vec![offline]);
    health.set(false, Condition::bad("partition_offline", "gone"));
    assert_eq!(next_report(&mut r, &mut d).await, Report::default());
    assert!(health.current().is_empty());
}

#[test]
fn with_no_channel_every_call_does_nothing() {
    // Outside a runtime, or run by hand: no channel.
    let health = Reporter::from_doze();
    assert!(!health.connected());
    health.raise(Condition::bad("x", "y"));
    assert!(health.current().is_empty());
}
