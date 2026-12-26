#![allow(clippy::unwrap_used)]

use super::*;

#[test]
fn what_a_living_daemon_gave_stands_and_a_dead_ones_does_not() {
    let dir = std::env::temp_dir().join(format!("dzd-ports-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let run = RunDir::of(&dir);
    std::fs::create_dir_all(run.path()).unwrap();
    let nothing = PortsHere {
        look: true,
        ..PortsHere::default()
    };
    assert_eq!(here(&dir), nothing, "nothing runs");

    let key = "80 port \"web\" of site";
    let mut cfg = doze_config::Config::default();
    cfg.moved_ports.insert(key.into(), 8081);
    record(&run, &cfg).unwrap();
    assert_eq!(here(&dir).given.get(key), Some(&8081));
    assert!(here(&dir).look);
    let text = std::fs::read_to_string(file(&run)).unwrap();
    let (_, ports) = text.split_once('\n').unwrap();
    std::fs::write(file(&run), format!("{} -\n{ports}", u32::MAX)).unwrap();
    assert_eq!(here(&dir), nothing, "a dead one's");

    // One that keeps no such record has them at the first by number.
    gone(&run);
    ctl::write_pid(&run).unwrap();
    assert_eq!(here(&dir), PortsHere::default());
    // One that gave none keeps none.
    record(&run, &cfg).unwrap();
    record(&run, &doze_config::Config::default()).unwrap();
    assert!(!file(&run).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_port_that_is_listened_at_is_someones() {
    let held = TcpListener::bind((doze_bind::LOOPBACK, 0)).unwrap();
    let port = held.local_addr().unwrap().port();
    assert!(someone_has(port, Transport::Tcp));
    assert!(someone_has(port, Transport::Both));
    let held = UdpSocket::bind((doze_bind::LOOPBACK, 0)).unwrap();
    let port = held.local_addr().unwrap().port();
    assert!(someone_has(port, Transport::Udp));
}
