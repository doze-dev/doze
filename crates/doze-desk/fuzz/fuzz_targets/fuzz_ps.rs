#![no_main]
//! Any `ps` output reads without a panic, and the config of each daemon found is in it.

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    for p in doze_desk::settings::leftovers::parse_ps(&text) {
        assert!(text.contains(p.daemon.as_str()));
    }
});
