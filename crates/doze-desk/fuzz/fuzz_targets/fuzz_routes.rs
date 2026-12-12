#![no_main]
//! Any domains, as a routes record's keys may be anything a person wrote: only valid ones reach the privileged script,
//! and nothing in it runs a second command.

use libfuzzer_sys::fuzz_target;
use doze_desk::settings::leftovers::{routable, route_script};

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let domains: Vec<String> = text.lines().map(str::to_owned).collect();
    for d in domains.iter().filter(|d| routable(d)) {
        assert!(d.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.'), "{d}");
    }
    let script = route_script(&domains);
    assert!(!script.contains('`') && !script.contains('$'));
    assert!(script.lines().filter(|l| l.starts_with("rm -f ")).all(|l| !l.contains(';')));
});
