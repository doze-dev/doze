#![no_main]
//! Any bytes, as a packet off the daemon's interface, without a panic; a packet written back is a whole IPv4 packet
//! no longer than the buffer. The table has a TCP and a UDP port, so UDP, its fragments and ICMP errors are reached;
//! the buffer has room after the packet, as the daemon's does, so an unreachable can be written.

use doze_names::nat::{PortTable, packet_len, translate_in};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let mut table = PortTable::default();
    table.add([198, 19, 3, 7], 5432, 51000);
    table.add_udp([198, 19, 3, 7], 53, 52001);
    let mut buf = data.to_vec();
    buf.resize(data.len() + 128, 0);
    if translate_in(&mut buf, data.len(), [198, 19, 0, 1], &table) {
        assert!(packet_len(&buf) <= buf.len() && buf.first().map(|b| b >> 4) == Some(4));
    }
});
